use super::*;
use std::io::Write as _;
use std::net::TcpListener;
use std::sync::Barrier;

#[test]
fn response_retry_boundary_is_strictly_above_capacity() {
    assert!(!response_needs_retry(&vec![0; 4095], 4096));
    assert!(!response_needs_retry(&vec![0; 4096], 4096));
    assert!(response_needs_retry(&vec![0; 4097], 4096));
    assert!(!response_needs_retry(&[], -1));
}

#[test]
fn pending_response_is_one_shot_and_invocation_scoped() {
    let response = || PendingResponse {
        operation: 4,
        request: b"request".to_vec(),
        response: b"response".to_vec(),
    };
    let mut pending = Some(response());
    assert_eq!(
        take_pending_response(&mut pending, 4, b"request"),
        Some(b"response".to_vec())
    );
    assert!(pending.is_none());
    assert_eq!(take_pending_response(&mut pending, 4, b"request"), None);

    pending = Some(response());
    assert_eq!(take_pending_response(&mut pending, 5, b"request"), None);
    assert!(pending.is_none());
    pending = Some(response());
    assert_eq!(take_pending_response(&mut pending, 4, b"different"), None);
    assert!(pending.is_none());
}

#[test]
fn artifact_size_is_rejected_before_read() {
    let path = std::env::temp_dir().join(format!(
        "sync-web-oversized-aot-{}-{}",
        std::process::id(),
        rand::random::<u64>()
    ));
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(AOT_ARTIFACT_LIMIT + 1).unwrap();
    drop(file);
    assert_eq!(
        read_artifact(path.to_str().unwrap()).unwrap_err(),
        "Wasmer kernel artifact exceeds 64 MiB"
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn shared_request_budget_enforces_calls_bytes_deadline_and_memory() {
    let operation_memory = Arc::new(Mutex::new(0));
    let budget = Arc::new(Mutex::new(RequestBudget {
        calls: HOST_CALL_LIMIT,
        bytes: 0,
        deadline: Instant::now() + REQUEST_TIMEOUT,
        operation_memory: operation_memory.clone(),
    }));
    assert_eq!(
        debit_budget(&budget, 0, true).unwrap_err(),
        "bounded host capability exhausted"
    );
    {
        let mut state = budget.lock().unwrap();
        state.calls = 0;
        state.bytes = HOST_BYTE_LIMIT;
    }
    assert_eq!(
        debit_budget(&budget, 1, false).unwrap_err(),
        "bounded host capability exhausted"
    );
    {
        let mut state = budget.lock().unwrap();
        state.bytes = 0;
        state.deadline = Instant::now() - Duration::from_millis(1);
    }
    assert_eq!(
        debit_budget(&budget, 0, false).unwrap_err(),
        "bounded host capability exhausted"
    );
    budget.lock().unwrap().deadline = Instant::now() + REQUEST_TIMEOUT;
    *operation_memory.lock().unwrap() = OPERATION_GUEST_MEMORY_LIMIT;
    assert_eq!(
        MemoryReservation::enter(budget, 1).err().unwrap(),
        "bounded nested evaluator exhausted"
    );
}

#[test]
#[ignore = "explicit operation-memory and detached-work containment probe"]
fn operation_memory_and_detached_work_are_bounded() {
    let request = || request_budget(Arc::new(Mutex::new(0)));
    let causal_memory = Arc::new(Mutex::new(0));
    let first_request = request_budget(causal_memory.clone());
    let maximum = MemoryReservation::enter(first_request, MEMORY_MAXIMUM_BYTES)
        .expect("admitted operation maximum");
    let detached_child = request_budget(causal_memory);
    assert!(MemoryReservation::enter(detached_child, 1).is_err());
    let independent = MemoryReservation::enter(request(), MEMORY_MAXIMUM_BYTES)
        .expect("independent operation has no cross-request admission");
    drop(independent);
    drop(maximum);

    let growth_request = request();
    let growth = MemoryReservation::enter(growth_request.clone(), WASM_PAGE_SIZE as u64)
        .expect("admitted growing guest");
    growth
        .reserve(OPERATION_GUEST_MEMORY_LIMIT - WASM_PAGE_SIZE as u64)
        .expect("growth reserves the remaining operation envelope");
    assert!(MemoryReservation::enter(growth_request.clone(), 1).is_err());
    growth.release(OPERATION_GUEST_MEMORY_LIMIT - WASM_PAGE_SIZE as u64);
    let recovered = MemoryReservation::enter(growth_request, 1).expect("growth release recovers");
    drop(recovered);
    drop(growth);

    let detached = (0..DETACHED_WORK_LIMIT)
        .map(|_| {
            let message = "x".repeat(1024 * 1024);
            let lease = DetachedLease::acquire(message.len()).expect("admitted detached work");
            (lease, message)
        })
        .collect::<Vec<_>>();
    assert_eq!(
        DetachedLease::acquire(1).err().unwrap(),
        "bounded detached work exhausted"
    );
    assert_eq!(
        DetachedLease::acquire(CAPABILITY_BODY_LIMIT + 1)
            .err()
            .unwrap(),
        "bounded detached message exceeded"
    );
    drop(detached);
}

#[test]
#[ignore = "explicit instantiated Wasm memory-growth containment probe"]
fn instantiated_memory_growth_is_reserved_rolled_back_and_released() {
    assert!(std::env::var_os("SYNC_WEB_WASMER_KERNEL").is_some());
    TEST_MEMORY_GROWS.store(0, Ordering::Release);
    TEST_MEMORY_GROW_ROLLBACK_BYTES.store(0, Ordering::Release);
    assert_eq!(
        crate::JOURNAL.evaluate("(length (make-byte-vector 33554432 1))"),
        "33554432"
    );
    assert!(TEST_MEMORY_GROWS.load(Ordering::Acquire) > 0);

    TEST_MEMORY_GROW_ROLLBACK_BYTES.store(0, Ordering::Release);
    assert!(
        crate::JOURNAL
            .evaluate("(make-byte-vector 1073741824 1)")
            .starts_with("(error")
    );
    assert_eq!(crate::JOURNAL.evaluate("(+ 20 22)"), "42");

    let compiled = compiled().unwrap();
    let operation_memory = Arc::new(Mutex::new(0));
    let budget = request_budget(operation_memory.clone());
    let reservation = MemoryReservation::enter(budget, WASM_PAGE_SIZE as u64).unwrap();
    let context = ReservationContext::enter(reservation.clone());
    let tunables = BoundedTunables(BaseTunables::for_target(compiled.engine.target()));
    let mut memory = tunables
        .create_host_memory(
            &MemoryType {
                minimum: Pages(1),
                maximum: Some(Pages(MEMORY_MAXIMUM.0 - 1)),
                shared: false,
            },
            &tunables.memory_style(&MemoryType {
                minimum: Pages(1),
                maximum: Some(Pages(MEMORY_MAXIMUM.0 - 1)),
                shared: false,
            }),
        )
        .unwrap();
    drop(context);
    TEST_MEMORY_GROW_ROLLBACK_BYTES.store(0, Ordering::Release);
    assert!(memory.0.grow(Pages(MEMORY_MAXIMUM.0 - 1)).is_err());
    assert!(TEST_MEMORY_GROW_ROLLBACK_BYTES.load(Ordering::Acquire) > 0);
    assert!(memory.0.try_clone().is_err());
    assert!(memory.0.copy().is_err());
    let reserved = reservation.bytes.load(Ordering::Acquire);
    let _ = memory.0.reset();
    assert_eq!(reservation.bytes.load(Ordering::Acquire), reserved);
    drop(memory);
    drop(reservation);
    assert_eq!(*operation_memory.lock().unwrap(), 0);
}

#[test]
#[ignore = "explicit multi-generation detached memory-containment probe"]
fn detached_descendants_share_causal_operation_memory() {
    assert!(std::env::var_os("SYNC_WEB_WASMER_KERNEL").is_some());
    let mut records = [[0_u8; SIZE]; 3];
    for record in &mut records {
        rand::thread_rng().fill_bytes(record);
        let leaf = PERSISTOR
            .leaf_set(crate::GENESIS_STR.as_bytes().to_vec())
            .unwrap();
        let root = PERSISTOR
            .branch_set(leaf, crate::NULL, crate::NULL)
            .unwrap();
        PERSISTOR.root_set(*record, Some(root), RootExpectation::Exact(None), None).unwrap();
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 1024];
            let _ = stream.read(&mut request);
            std::thread::sleep(Duration::from_secs(5));
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
        }
    });
    let id = |record: Word| format!("(hex-string->byte-vector \"{}\")", hex::encode(record));
    let child_c = "(let ((hold (make-byte-vector 104857600 1))) (set! *sync-state* (sync-cons (sync-car (sync-state)) #u(99))) (length hold))";
    let child_b = format!(
        "(let ((hold (make-byte-vector 157286400 1))) (sync-call '{} #f {}) (sync-http 'get \"http://{address}/b\") (length hold))",
        child_c,
        id(records[2])
    );
    let child_a = format!(
        "(let ((hold (make-byte-vector 314572800 1))) (sync-call '{} #f {}) (sync-http 'get \"http://{address}/a\") (length hold))",
        child_b,
        id(records[1])
    );
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let invoke = format!("(sync-call '{} #f {})", child_a, id(records[0]));
    assert_eq!(
        runtime
            .block_on(async { tokio::task::block_in_place(|| crate::JOURNAL.evaluate(&invoke)) }),
        "#t"
    );
    std::thread::sleep(Duration::from_secs(2));
    let inspect = format!("(sync-call '(sync-cdr (sync-state)) #t {})", id(records[2]));
    assert_ne!(
        runtime
            .block_on(async { tokio::task::block_in_place(|| crate::JOURNAL.evaluate(&inspect)) }),
        "#u(99)"
    );
    assert_eq!(crate::JOURNAL.evaluate("(+ 20 22)"), "42");
    server.join().unwrap();
    for record in records {
        PERSISTOR.root_set(record, None, RootExpectation::Present, None).unwrap();
    }
}

#[test]
fn first_commit_collision_serializes_one_reevaluation() {
    assert!(std::env::var_os("SYNC_WEB_WASMER_KERNEL").is_some());
    let mut record = [0_u8; SIZE];
    rand::thread_rng().fill_bytes(&mut record);
    let leaf = PERSISTOR
        .leaf_set(crate::GENESIS_STR.as_bytes().to_vec())
        .unwrap();
    let root = PERSISTOR
        .branch_set(leaf, crate::NULL, crate::NULL)
        .unwrap();
    PERSISTOR.root_set(record, Some(root), RootExpectation::Exact(None), None).unwrap();
    TEST_SNAPSHOT_BARRIERS
        .lock()
        .expect("test snapshot barriers")
        .insert(record, Arc::new(Barrier::new(2)));
    TEST_EVALUATIONS
        .lock()
        .expect("test evaluation counts")
        .insert(record, 0);
    let handles = (1..=2)
            .map(|value| {
                std::thread::spawn(move || {
                    crate::JOURNAL.evaluate_record_with_context(
                        record,
                        &format!(
                            "(begin (let loop ((i 0)) (if (= i 20000000) #t (loop (+ i 1)))) (set! *sync-state* (sync-cons (sync-car (sync-state)) #u({value}))) #t)"
                        ),
                        None,
                    )
                })
            })
            .collect::<Vec<_>>();
    for handle in handles {
        assert_eq!(handle.join().expect("collision worker"), "#t");
    }
    TEST_SNAPSHOT_BARRIERS
        .lock()
        .expect("test snapshot barriers")
        .remove(&record);
    assert_eq!(
        TEST_EVALUATIONS
            .lock()
            .expect("test evaluation counts")
            .remove(&record),
        Some(3),
        "two initial evaluations plus exactly one serialized retry"
    );
    PERSISTOR.root_set(record, None, RootExpectation::Present, None).unwrap();
}

#[test]
fn persist_delete_rejects_temporary_handle() {
    let record: Word = rand::random();
    let node = PERSISTOR.leaf_set(record.to_vec()).unwrap();
    PERSISTOR.root_set(record, Some(node), RootExpectation::Exact(None), None).unwrap();
    let (_, guard) = PERSISTOR.root_pin(record).unwrap().unwrap();
    let pin = guard.handle();

    assert_eq!(capabilities::persist(4, &pin), Err("root-delete".into()));
    assert_eq!(PERSISTOR.root_get(pin).unwrap(), node);
    assert_eq!(PERSISTOR.root_get(record).unwrap(), node);
    assert_eq!(capabilities::persist(4, &record), Ok(Vec::new()));
    assert_eq!(capabilities::persist(4, &record), Err("root-delete".into()));
    assert_eq!(PERSISTOR.leaf_get(node).unwrap(), record.to_vec());
}

#[test]
fn record_pin_survives_guest_return_and_releases_after_commit_or_abort() {
    for commit in [true, false] {
        let a: Word = rand::random();
        let b: Word = rand::random();
        let loader = PERSISTOR.leaf_set(GENESIS_STR.as_bytes().to_vec()).unwrap();
        let initial = PERSISTOR.branch_set(loader, NULL, NULL).unwrap();
        PERSISTOR.root_set(a, Some(initial), RootExpectation::Exact(None), None).unwrap();
        let leaf = PERSISTOR.leaf_set(a.to_vec()).unwrap();
        let child = PERSISTOR.branch_set(leaf, NULL, [11; SIZE]).unwrap();
        let sibling = PERSISTOR.leaf_set(b.to_vec()).unwrap();
        let snapshot = PERSISTOR.branch_set(child, sibling, [12; SIZE]).unwrap();
        PERSISTOR.root_set(b, Some(snapshot), RootExpectation::Exact(None), None).unwrap();

        let (arrived, arrival) = std::sync::mpsc::channel();
        let (resume, resumed) = std::sync::mpsc::channel();
        TEST_COMMIT_PAUSES.lock().unwrap().insert(a, (arrived, resumed));
        let body = if commit {
            "(set! *sync-state* (sync-cons (sync-car *sync-state*) child)) #t"
        } else {
            "(error 'record-pin-test \"abort after observation\")"
        };
        let query = format!(
            "(let ((child (sync-car (sync-record! (hex-string->byte-vector \"{}\"))))) {body})",
            hex::encode(b)
        );
        let worker = std::thread::spawn(move || crate::JOURNAL.evaluate_record_with_context(a, &query, None));
        let pins = arrival.recv_timeout(Duration::from_secs(10)).expect("guest returned");
        assert_eq!(pins.len(), 1);
        assert_eq!(PERSISTOR.root_get(pins[0]).unwrap(), snapshot);
        let replacement = PERSISTOR.leaf_set(b"replacement record".to_vec()).unwrap();
        assert!(PERSISTOR.root_set(b, Some(replacement), RootExpectation::Exact(Some(snapshot)), None).unwrap());
        assert_eq!(PERSISTOR.leaf_get(sibling).unwrap(), b);
        assert_eq!(PERSISTOR.branch_get(child).unwrap().0, leaf);
        resume.send(()).unwrap();
        let output = worker.join().unwrap();
        assert!(PERSISTOR.root_get(pins[0]).is_err());
        assert!(PERSISTOR.leaf_get(sibling).is_err());
        assert_eq!(PERSISTOR.root_get(b).unwrap(), replacement);
        assert_eq!(PERSISTOR.leaf_get(replacement).unwrap(), b"replacement record");
        PERSISTOR.root_set(b, None, RootExpectation::Present, None).unwrap();
        if commit {
            assert_eq!(output, "#t");
            assert_eq!(PERSISTOR.branch_get(PERSISTOR.root_get(a).unwrap()).unwrap().1, child);
            assert_eq!(PERSISTOR.leaf_get(leaf).unwrap(), a);
        } else {
            assert!(output.contains("abort after observation"), "{output}");
            assert_eq!(PERSISTOR.root_get(a).unwrap(), initial);
            assert!(PERSISTOR.branch_get(child).is_err());
        }
        PERSISTOR.root_set(a, None, RootExpectation::Present, None).unwrap();
        assert!(PERSISTOR.leaf_get(leaf).is_err());
    }
}

#[test]
fn record_binding_result_and_access_matrix() {
    let a: Word = rand::random();
    let b: Word = rand::random();
    let loader = PERSISTOR.leaf_set(GENESIS_STR.as_bytes().to_vec()).unwrap();
    let initial = PERSISTOR.branch_set(loader, NULL, NULL).unwrap();
    PERSISTOR.root_set(a, Some(initial), RootExpectation::Exact(None), None).unwrap();
    let id = format!("(hex-string->byte-vector \"{}\")", hex::encode(b));
    let evaluate = |query: &str| crate::JOURNAL.evaluate_record_with_context(a, query, None);
    let step = |operation: &str, expected: &str| {
        assert_eq!(evaluate(&format!("(sync-record! {id} {operation})")), expected);
    };
    let absent = || assert_eq!(evaluate(&format!("(sync-null? (sync-record! {id}))")), "#t");
    absent();
    assert_eq!(
        evaluate(&format!(
            "(let ((id {id})) (catch #t (lambda () (sync-let ((id id)) (sync-record! id (sync-cons #u(9) (sync-null)))) #f) (lambda args #t)))"
        )),
        "#t"
    );
    absent();
    step("(sync-cons #u(1) (sync-null)) (sync-null)", "#t");
    step("(sync-cons #u(2) (sync-null)) (sync-null)", "#f");
    assert_eq!(evaluate(&format!("(sync-car (sync-record! {id}))")), "#u(1)");
    step("(sync-cons #u(2) (sync-null))", "#t");
    step("(sync-null) (sync-cons #u(1) (sync-null))", "#f");
    assert_eq!(evaluate(&format!("(sync-car (sync-record! {id}))")), "#u(2)");
    step(&format!("(sync-null) (sync-record! {id})"), "#t");
    absent();
    assert_eq!(PERSISTOR.root_get(a).unwrap(), initial);
    PERSISTOR.root_set(a, None, RootExpectation::Present, None).unwrap();
}

fn capability_test_state() -> State {
    let budget = request_budget(Arc::new(Mutex::new(0)));
    State {
        memory: None,
        budget,
        record: crate::NULL,
        scenario: None,
        isolated_persistor: None,
        record_pins: Vec::new(),
        capability_cache: HashMap::new(),
        capability_pending: HashMap::new(),
        persist_response: None,
        capability_response: None,
        persist_ops: [0; 16],
        capability_ops: [0; 16],
        capability_request_bytes: [0; 16],
        capability_request_max: [0; 16],
        response_capacity: 0,
        persist_ns: 0,
        capability_ns: 0,
    }
}

#[test]
fn record_observation_capability_owns_temporary_pin() {
    let record: Word = rand::random();
    let node = PERSISTOR.leaf_set(record.to_vec()).unwrap();
    PERSISTOR.root_set(record, Some(node), RootExpectation::Exact(None), None).unwrap();
    let mut state = capability_test_state();
    state.isolated_persistor = Some(MemoryPersistor::isolated(DEFAULT_MAX_LEAF_BYTES));
    assert!(capability(8, &record, &mut state).is_err());
    assert!(state.record_pins.is_empty());
    state.isolated_persistor = None;
    assert!(capability(8, &record[..SIZE - 1], &mut state).is_err());
    let response = |word: Word| {
        format!("#u({})", word.map(|byte| byte.to_string()).join(" ")).into_bytes()
    };
    assert_eq!(capability(8, &record, &mut state).unwrap(), response(node));
    assert_eq!(state.record_pins.len(), 1);
    PERSISTOR.root_set(record, None, RootExpectation::Present, None).unwrap();
    assert_eq!(capability(8, &record, &mut state).unwrap(), response(NULL));
    assert_eq!(state.record_pins.len(), 1);
    assert_eq!(PERSISTOR.leaf_get(node).unwrap(), record);
    drop(state);
    assert!(PERSISTOR.leaf_get(node).is_err());
}

#[test]
fn record_update_capability_checks_expectation() {
    let record: Word = rand::random();
    let node = MemoryPersistor::new().leaf_set(record.to_vec()).unwrap();
    let mut install = vec![1];
    install.extend(record);
    install.extend(node);
    install.push(2);
    install.extend(node);
    install.extend((SIZE as u32).to_be_bytes());
    install.extend(record);
    let mut state = capability_test_state();
    assert_eq!(capability(9, &install, &mut state).unwrap(), b"#t");
    assert_eq!(capability(9, &install, &mut state).unwrap(), b"#f");
    assert_eq!(PERSISTOR.root_get(record).unwrap(), node);
    assert_eq!(PERSISTOR.leaf_get(node).unwrap(), record);
    let mut delete = vec![2];
    delete.extend(record);
    delete.extend(NULL);
    delete.extend(node);
    assert_eq!(capability(9, &delete, &mut state).unwrap(), b"#t");
    assert!(PERSISTOR.root_get(record).is_err());
    assert!(PERSISTOR.leaf_get(node).is_err());
}

#[test]
#[ignore = "explicit many-root parent-allocation containment probe"]
fn sync_all_many_roots_fails_before_unbounded_materialization() {
    assert!(std::env::var_os("SYNC_WEB_WASMER_KERNEL").is_some());
    let _guard = crate::LOCK.lock().expect("many-root lock");
    let leaf = PERSISTOR
        .leaf_set(crate::GENESIS_STR.as_bytes().to_vec())
        .unwrap();
    let root = PERSISTOR
        .branch_set(leaf, crate::NULL, crate::NULL)
        .unwrap();
    let records = (1_u64..=(CAPABILITY_BODY_LIMIT / SIZE + 1) as u64)
        .map(|index| {
            let mut record = [0_u8; SIZE];
            record.copy_from_slice(&Sha256::digest(index.to_be_bytes()));
            PERSISTOR.root_set(record, Some(root), RootExpectation::Exact(None), None).unwrap();
            record
        })
        .collect::<Vec<_>>();
    let mut state = capability_test_state();
    assert_eq!(persist(1, &[]).unwrap_err(), "bounded root-list");
    assert_eq!(
        capability(3, &[], &mut state).unwrap_err(),
        "bounded capability response exceeded"
    );
    let large_leaf = PERSISTOR
        .leaf_set(vec![7; CAPABILITY_BODY_LIMIT + 1])
        .unwrap();
    assert_eq!(
        persist(8, &large_leaf).unwrap().len(),
        CAPABILITY_BODY_LIMIT + 1
    );
    assert_eq!(
        persist(11, &large_leaf).unwrap().len(),
        CAPABILITY_BODY_LIMIT + 2
    );
    for record in records {
        PERSISTOR.root_set(record, None, RootExpectation::Present, None).unwrap();
    }
}


#[test]
fn scheme_capability_strings_use_the_structural_reader() {
    assert_eq!(parse_scheme_string(r#""https://example.test/a""#).unwrap(), "https://example.test/a");
    assert!(parse_scheme_string(r#""https://example.test/a" trailing"#).is_err());
    assert!(parse_scheme_string(r#"prefix "https://example.test/a""#).is_err());
    assert!(parse_scheme_string(r#"("https://example.test/a")"#).is_err());
    assert!(parse_scheme_string("\"unterminated").is_err());
    assert!(parse_scheme_string(r#""url" #;(ignored)"#).is_err());
    assert!(parse_scheme_string(r#"(begin "url")"#).is_err());
    assert_eq!(parse_scheme_string(r#"  "a\"b\\c"  "#).unwrap(), "a\"b\\c");
}
