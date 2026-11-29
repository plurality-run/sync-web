use super::*;
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn temporary_directory(label: &str) -> std::path::PathBuf {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let path = std::env::temp_dir().join(format!(
        "sync-web-{label}-{}-{nonce}", std::process::id()
    ));
    fs::create_dir(&path).unwrap();
    path
}

// SIGKILL preserves the host page cache: this is not a power-loss simulation.
#[test]
fn root_set_process_crash() {
    const CHILD_DB: &str = "SYNC_WEB_TEST_ROOT_SET_CRASH_DB";
    let handle = [0x42; SIZE];
    let zero = [0; SIZE];
    if let Some(path) = std::env::var_os(CHILD_DB) {
        let path = std::path::PathBuf::from(path);
        let source = MemoryPersistor::new();
        let shared = source.leaf_set(vec![42; 256]).unwrap();
        let database = DatabasePersistor::new(path.to_str().unwrap());
        database.root_set(handle, Some(zero), RootExpectation::Exact(None), None).unwrap();
        // External syscall probes arm only after database creation, before root_set.
        fs::write(path.with_extension("armed"), b"ready").unwrap();
        let mut root = zero;
        let mut history = zero;
        for index in 1..=32_u8 {
            let value = source.leaf_set(vec![index; 256]).unwrap();
            history = source.branch_set(history, value, [index; SIZE]).unwrap();
            let next = source.branch_set(shared, history, zero).unwrap();
            database.root_set(handle, Some(next), RootExpectation::Exact(Some(root)), Some(&source)).unwrap();
            root = next;
        }
        fs::write(path.with_extension("ready"), root).unwrap();
        loop {
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    let directory = temporary_directory("root-crash");
    for round in 0..3 {
        let path = directory.join(format!("database-{round}"));
        let ready = path.with_extension("ready");
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact", "persistor::tests::durability::root_set_process_crash", "--nocapture",
            ])
            .env(CHILD_DB, &path)
            .spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        let acknowledged = loop {
            if ready.exists() { break true; }
            if child.try_wait().unwrap().is_some() || Instant::now() >= deadline { break false; }
            std::thread::sleep(Duration::from_millis(10));
        };
        let _ = child.kill();
        child.wait().unwrap();
        assert!(acknowledged, "child did not acknowledge its root batches");
        let expected: Word = fs::read(&ready).unwrap().try_into().unwrap();
        {
            let database = DatabasePersistor::new(path.to_str().unwrap());
            assert_eq!(database.root_get(handle).unwrap(), expected);
            let (shared, mut history, digest) = database.branch_get(expected).unwrap();
            assert_eq!(digest, zero);
            assert_eq!(database.leaf_get(shared).unwrap(), vec![42; 256]);
            for index in (1..=32_u8).rev() {
                let (previous, value, digest) = database.branch_get(history).unwrap();
                assert_eq!(digest, [index; SIZE]);
                assert_eq!(database.leaf_get(value).unwrap(), vec![index; 256]);
                history = previous;
            }
            assert_eq!(history, zero);
            let db = database.db.read().unwrap();
            for (name, count) in [("roots", 1), ("branches", 33), ("leaves", 33)] {
                assert_eq!(db.iterator_cf(db.cf_handle(name).unwrap(), IteratorMode::Start).count(), count);
            }
            let mut references = 0;
            for entry in db.iterator_cf(db.cf_handle("references").unwrap(), IteratorMode::Start) {
                let (node, bytes) = entry.unwrap();
                // The null sentinel is not a stored graph node.
                if node.as_ref() != zero {
                    references += 1;
                    assert_eq!(usize::from_ne_bytes(bytes.as_ref().try_into().unwrap()), 1);
                }
            }
            assert_eq!(references, 66);
        }
    }
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn root_set_reopen_and_reject_invalid_updates() {
    let directory = temporary_directory("root-reopen");
    let path = directory.join("database");
    let handle = [0x43; SIZE];
    let zero = [0; SIZE];
    let mut root = zero;
    for round in 0..4_u8 {
        let database = DatabasePersistor::new(path.to_str().unwrap());
        if round == 0 { database.root_set(handle, Some(zero), RootExpectation::Exact(None), None).unwrap(); }
        assert_eq!(database.root_get(handle).unwrap(), root);
        for index in 1..=16_u8 {
            let source = MemoryPersistor::new();
            let content = vec![round, index];
            let next = source.leaf_set(content.clone()).unwrap();
            database.root_set(handle, Some(next), RootExpectation::Exact(Some(root)), Some(&source)).unwrap();
            assert!(!database.root_set(handle, Some(next), RootExpectation::Exact(Some(root)), Some(&source)).unwrap());
            assert!(!database.root_set([0xff; SIZE], Some(next), RootExpectation::Exact(Some(next)), Some(&source)).unwrap());
            assert!(database.root_set(handle, Some([0xee; SIZE]), RootExpectation::Exact(Some(next)), Some(&source)).is_err());
            let (_, temporary) = database.root_pin(handle).unwrap().unwrap();
            assert!(database.root_set(temporary.handle(), Some(next), RootExpectation::Exact(Some(next)), Some(&source)).is_err());
            drop(temporary);
            assert_eq!(database.root_get(handle).unwrap(), next);
            assert_eq!(database.leaf_get(next).unwrap(), content);
            if root != zero { assert!(database.leaf_get(root).is_err()); }
            root = next;
        }
    }
    {
        let database = DatabasePersistor::new(path.to_str().unwrap());
        assert_eq!(database.root_get(handle).unwrap(), root);
        assert_eq!(database.leaf_get(root).unwrap(), vec![3, 16]);
        let db = database.db.read().unwrap();
        let count = db.get_cf(db.cf_handle("references").unwrap(), root).unwrap().unwrap();
        assert_eq!(usize::from_ne_bytes(count.as_slice().try_into().unwrap()), 1);
        for name in ["roots", "leaves"] {
            assert_eq!(db.iterator_cf(db.cf_handle(name).unwrap(), IteratorMode::Start).count(), 1);
        }
    }
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn root_set_concurrent_compare_has_one_winner() {
    let directory = temporary_directory("root-concurrent");
    let path = directory.join("database");
    let handle = [0x44; SIZE];
    let zero = [0; SIZE];
    let database = DatabasePersistor::new(path.to_str().unwrap());
    database.root_set(handle, Some(zero), RootExpectation::Exact(None), None).unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let results = std::thread::scope(|scope| {
        let workers: Vec<_> = (1..=2_u8).map(|value| {
            let barrier = barrier.clone();
            let database = &database;
            scope.spawn(move || {
                let source = MemoryPersistor::new();
                let next = source.leaf_set(vec![value; 4096]).unwrap();
                barrier.wait();
                (next, value, database.root_set(handle, Some(next), RootExpectation::Exact(Some(zero)), Some(&source)))
            })
        }).collect();
        workers.into_iter().map(|worker| worker.join().unwrap()).collect::<Vec<_>>()
    });
    assert_eq!(results.iter().filter(|(_, _, result)| matches!(result, Ok(true))).count(), 1);
    let (winner, value, _) = results.iter().find(|(_, _, result)| matches!(result, Ok(true))).unwrap();
    let loser = results.iter().find(|(_, _, result)| matches!(result, Ok(false))).unwrap().0;
    assert_eq!(database.root_get(handle).unwrap(), *winner);
    assert!(database.leaf_get(loser).is_err());
    drop(database);
    {
        let database = DatabasePersistor::new(path.to_str().unwrap());
        assert_eq!(database.root_get(handle).unwrap(), *winner);
        assert_eq!(database.leaf_get(*winner).unwrap(), vec![*value; 4096]);
        assert!(database.leaf_get(loser).is_err());
    }
    fs::remove_dir_all(directory).unwrap();
}
