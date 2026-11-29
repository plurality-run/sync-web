mod common;
use common::EVAL_RECORD;
use journal_sdk::JOURNAL;

#[test]
fn record_loader_receives_whole_record_before_dispatch() {
    let id = "#u(114 101 99 111 114 100 45 108 111 97 100 105 110 103 45 116 101 115 116 0 0 0 0 0 0 0 0 0 0 0 0 1)";
    let call = |query: &str| JOURNAL.evaluate(&format!("(sync-call '{query} #t {id})"));
    assert_eq!(JOURNAL.evaluate(&format!("(sync-record! {id} {EVAL_RECORD} (sync-null))")), "#t");
    assert_eq!(call("(+ 1 2)"), "3");
    assert_eq!(call("'fresh"), "fresh");

    let loader = "(lambda (record)
                      (let ((value (sync-cdr record)))
                        (lambda (query)
                          (case (car query)
                            ((read) (list record (list value (cadr query))))
                            ((write) (list (sync-cons (sync-car record) (cadr query)) #f))
                            ((empty) (list record '()))
                            ((nested) (list record '((nested #f) ())))
                            ((malformed) #f)
                            ((short) (list record))
                            ((long) (list (sync-cons (sync-car record) #u(99)) 'result 'extra))
                            ((improper) (cons record 'result))
                            ((old-order) (cons 'result record))
                            ((bad-state) (list 42 'result))
                            (else (error 'test-error \"dispatch failed\"))))))";
    let install = format!(
        "(let ((record (sync-cons (expression->byte-vector '{loader}) #u(7))))
           (set! *sync-state* record)
           (cadr ((sync-eval record) '(read marker))))"
    );
    let nested = call(&install);
    assert_eq!(nested, "(#u(7) marker)");
    assert_eq!(call("(read marker)"), nested);
    assert_eq!(call("(write #u(9))"), "#f");
    assert_eq!(call("(empty)"), "()");
    assert_eq!(call("(nested)"), "((nested #f) ())");
    for query in ["(malformed)", "(short)", "(long)", "(improper)", "(old-order)", "(bad-state)", "(throw)"] {
        let error = call(query);
        assert!(error.starts_with("(error "), "{query}: {error}");
        assert_eq!(call("(read after)"), "(#u(9) after)");
    }
}
