mod common;
use common::EVAL_RECORD;
use hex;
use journal_sdk::{Word, JOURNAL, SIZE};
use rand::RngCore;

pub fn setup() -> impl Fn(&str, &str) {
    let mut seed: Word = [0 as u8; SIZE];
    rand::thread_rng().fill_bytes(&mut seed);
    let record = hex::encode(seed);

    assert!(
        JOURNAL
            .evaluate(format!("(sync-record! (hex-string->byte-vector \"{}\") {EVAL_RECORD} (sync-null))", record,).as_str())
            == "#t",
        "Unable to set up new Journal",
    );

    move |expression, expected| {
        let result = JOURNAL.evaluate(
            format!(
                "(sync-call '{} #t (hex-string->byte-vector \"{}\"))",
                expression, record,
            )
            .as_str(),
        );

        assert!(
            result == String::from(expected),
            "Assertion failed: {} --> {} not {}",
            expression,
            result,
            expected,
        );
    }
}

#[test]
fn test_standard() {
    let assert = setup();
    assert("4", "4");
    assert("(+ 2 2)", "4");
    assert(
        "(/ 1 0)",
        "(error 'division-by-zero \"/: division by zero, (/ 1 0)\" ((data (\"~A: division by zero, (~A ~S ~S)\" / / 1 0))))",
    );
    assert(
        "\"x",
        "(error 'string-read-error \"end of input encountered while in a string\" ((data (\"end of input encountered while in a string\"))))",
    );
}

#[test]
fn test_trailing_comment_at_end() {
    let result = JOURNAL.evaluate("(+ 2 2) ; trailing comment");
    assert_eq!(result, "4");
}

#[test]
fn test_time_utc_format() {
    let result = JOURNAL.evaluate("(system-time-utc)");
    assert!(result.starts_with('\"'));
    assert!(result.ends_with("Z\""));
    assert!(result.contains('T'));
}

#[test]
fn test_time_unix_format() {
    let result = JOURNAL.evaluate("(system-time-unix)");
    let parsed = result
        .parse::<i64>()
        .expect("system-time-unix should return an integer");
    assert!(parsed > 0, "system-time-unix should be a positive epoch value");
}

#[test]
fn test_time_utc_from_unix() {
    let result = JOURNAL.evaluate("(system-time-utc 0)");
    assert_eq!(result, "\"1970-01-01T00:00:00Z\"");
}

#[test]
fn test_time_unix_from_utc() {
    let result = JOURNAL.evaluate("(system-time-unix \"1970-01-01T00:00:00Z\")");
    assert_eq!(result, "0");
}

#[test]
fn test_sync_load() {
    let assert = setup();
    assert(
        "(let* ((code '(lambda (state) (define* (self (arg #f)) (if arg arg state))))
                (node (sync-cons (expression->byte-vector code) (sync-null))))
           ((sync-eval node) 'hello))",
        "hello",
    );
    assert(
        "(let* ((code '(lambda (state) (define* (self (arg #f)) (if arg arg state))))
                (node (sync-cons (expression->byte-vector code) (sync-null))))
           (sync-node? ((sync-eval node))))",
        "#t",
    );
}

#[test]
fn stateful_record_persists_across_requests() {
    let record = "737461746566756c2d6669787475726500000000000000000000000000000000";
    let install = format!(
        "(sync-record! (hex-string->byte-vector \"{record}\")
           (sync-cons
            (expression->byte-vector
             '(lambda (state)
                (lambda (query)
                  (if (eq? query 'read)
                      (list state (byte-vector->expression (sync-cdr state)))
                      (list (sync-cons (sync-car state) (expression->byte-vector query)) 'stored)))))
            (expression->byte-vector 0))
           (sync-null))"
    );
    assert_eq!(JOURNAL.evaluate(&install), "#t");
    let request = |query| {
        JOURNAL.evaluate(&format!(
            "(sync-call '{query} #t (hex-string->byte-vector \"{record}\"))"
        ))
    };
    assert_eq!(request("read"), "0");
    assert_eq!(request("7"), "stored");
    assert_eq!(request("read"), "7");
    assert_eq!(request("9"), "stored");
    assert_eq!(request("read"), "9");
}
