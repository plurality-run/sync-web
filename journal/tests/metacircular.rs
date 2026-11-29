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
fn metacircular_evaluation() {
    let assert = setup();
    assert(include_str!("fixtures/metacircular.scm"), "\"Installed metacircular interface\"");
    assert("4", "4");
    assert("(+ 2 2)", "4");
    assert("(define a 8)", "8");
    assert("a", "8");
    assert("(if #f 0 1)", "1");
    assert("'(1 2 3 4)", "(1 2 3 4)");
    assert("(eval '(+ 2 2))", "4");
    assert("(apply + '(1 2 3 4))", "10");
    assert("(undefine a)", "()");
    assert("(byte-vector->hex-string #u(0 255))", "\"00ff\"");
    assert("(hex-string->byte-vector \"00ff\")", "#u(0 255)");
    assert(
        "(expression->byte-vector '(+ 2 2))",
        "#u(40 43 32 50 32 50 41)",
    );
    assert(
        "(byte-vector->expression #u(40 43 32 50 32 50 41))",
        "(+ 2 2)",
    );
}
