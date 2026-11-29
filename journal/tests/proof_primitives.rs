use journal_sdk::JOURNAL;

#[test]
fn slice_returns_selected_material_and_query_result() {
    let result = JOURNAL.evaluate(
        r#"(let* ((input (sync-cons #u(1) #u(2)))
                  (calls 0)
                  (answer (sync-slice input
                            (lambda (node)
                              (set! calls (+ calls 1))
                              (list (sync-car node) #f '())))))
             (and (= calls 1)
                  (list? answer) (= (length answer) 2)
                  (equal? (cadr answer) '(#u(1) #f ()))
                  (equal? (sync-digest (car answer)) (sync-digest input))
                  (equal? (sync-car (car answer)) #u(1))
                  (sync-stub? (sync-cdr (car answer)))
                  (equal? (sync-cdr input) #u(2))))"#,
    );
    assert_eq!(result, "#t");
}

#[test]
fn slice_errors_restore_trace_scope() {
    let result = JOURNAL.evaluate(
        r#"(let* ((input (sync-cons #u(1) #u(2)))
                  (caught (catch 'expected
                            (lambda ()
                              (sync-slice input (lambda (node)
                                (sync-car node)
                                (error 'expected "stop")))
                              #f)
                            (lambda args #t)))
                  (answer (sync-slice input sync-cdr)))
             (and caught
                  (equal? (cadr answer) #u(2))
                  (sync-stub? (sync-car (car answer)))
                  (equal? (sync-cdr (car answer)) #u(2))))"#,
    );
    assert_eq!(result, "#t");
}

#[test]
fn nested_slice_keeps_inner_selection_separate() {
    let result = JOURNAL.evaluate(
        r#"(let* ((input (sync-cons #u(1) #u(2)))
                  (outer (sync-slice input
                           (lambda (node)
                             (let ((inner (sync-slice node sync-car)))
                               (list inner (sync-cdr node)))))))
             (let ((inner (car (cadr outer))))
               (and (equal? (cadr inner) #u(1))
                    (equal? (sync-car (car inner)) #u(1))
                    (sync-stub? (sync-cdr (car inner)))
                    (sync-stub? (sync-car (car outer)))
                    (equal? (sync-cdr (car outer)) #u(2))
                    (equal? (cadr (cadr outer)) #u(2)))))"#,
    );
    assert_eq!(result, "#t");
}

#[test]
fn slice_denies_captured_record_write_and_allows_nested_read() {
    let result = JOURNAL.evaluate(
        r#"(let* ((input (sync-cons #u(1) #u(2)))
                  (id (sync-digest #u(207 66 129)))
                  (record-op sync-record!)
                  (before (record-op id))
                  (denied (catch #t
                            (lambda ()
                              (sync-slice input (lambda (node) (record-op id node)))
                              #f)
                            (lambda args #t)))
                  (answer (sync-slice input (lambda (node)
                            (list (record-op id) (sync-cdr node))))))
             (and denied
                  (equal? (record-op id) before)
                  (equal? (cadr answer) (list before #u(2)))
                  (sync-stub? (sync-car (car answer)))
                  (equal? (sync-cdr (car answer)) #u(2))))"#,
    );
    assert_eq!(result, "#t");
}

#[test]
fn merge_preserves_exact_availability() {
    let result = JOURNAL.evaluate(
        r#"(let* ((full (sync-cons #u(1) (sync-cons #u(2) #u(3))))
                  (hidden (sync-cut #u(3)))
                  (left (sync-cons #u(1) (sync-cut (sync-cdr full))))
                  (right (sync-cons (sync-cut #u(1)) (sync-cons #u(2) hidden)))
                  (merged (sync-merge left right)))
             (and (equal? (sync-digest merged) (sync-digest full))
                  (equal? (sync-car merged) #u(1))
                  (equal? (sync-car (sync-cdr merged)) #u(2))
                  (sync-stub? (sync-cdr (sync-cdr merged)))
                  (equal? (sync-merge right left) merged)
                  (equal? (sync-merge merged merged) merged)
                  (catch #t
                    (lambda () (sync-merge left (sync-cons #u(4) #u(5))) #f)
                    (lambda args #t))
                  (sync-stub? (sync-cdr left))
                  (sync-stub? (sync-car right))
                  (equal? (sync-cdr (sync-cdr right)) hidden)))"#,
    );
    assert_eq!(result, "#t");
}
