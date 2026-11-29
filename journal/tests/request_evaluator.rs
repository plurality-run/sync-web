#![cfg(feature = "wasmer-evaluator")]

use std::fs;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn journal_sdk() -> Command {
    Command::new(env!("CARGO_BIN_EXE_journal-sdk"))
}

#[cfg(feature = "embedded-ledger")]
fn ledger() -> Command {
    Command::new(env!("CARGO_BIN_EXE_ledger"))
}

fn temporary_database(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "sync-web-{name}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time")
            .as_nanos()
    ))
}

#[cfg(feature = "embedded-ledger")]
fn ledger_control_probe(database: &std::path::Path) -> std::process::Output {
    ledger()
        .args([
            "--database",
            database.to_str().unwrap(),
            "--secret",
            "request-evaluator-test-root",
            "--evaluate",
            r#"((function evaluate!) (arguments ((query (call! :resource absent :method read)))) (authentication ((credentials "request-evaluator-test-interface"))))"#,
        ])
        .env("SYNC_WEB_INTERFACE_SECRET", "request-evaluator-test-interface")
        .output()
        .expect("Ledger Control request")
}

#[cfg(feature = "embedded-ledger")]
fn assert_ledger_control(output: &std::process::Output, phase: &str) {
    assert!(
        output.status.success(),
        "{phase}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result = String::from_utf8_lossy(&output.stdout);
    assert!(
        result.starts_with("(error 'resource-error ") && result.contains("No resource binding"),
        "{phase}: expected installed Control to reject a missing resource, got {result}"
    );
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("wasmer-runtime-attestation evaluator=wasmer-nofuel"),
        "{phase}: missing Wasmer attestation"
    );
}

#[test]
fn server_request_evaluator_fails_closed_without_verified_aot() {
    let missing_database = temporary_database("journal-missing-aot");
    let missing = journal_sdk()
        .args(["--database", missing_database.to_str().unwrap()])
        .arg("--evaluate")
        .arg("(+ 1 2)")
        .env_remove("SYNC_WEB_WASMER_KERNEL")
        .env_remove("SYNC_WEB_WASMER_KERNEL_SHA256")
        .output()
        .expect("journal-sdk without AOT");
    assert_eq!(missing.status.code(), Some(78));
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("Journal request evaluator unavailable")
    );
    assert!(!missing_database.exists(), "failed health created Journal database");

    let invalid_database = temporary_database("journal-invalid-aot");
    let invalid = journal_sdk()
        .args(["--database", invalid_database.to_str().unwrap()])
        .arg("--evaluate")
        .arg("(+ 1 2)")
        .env("SYNC_WEB_WASMER_KERNEL", "/missing/kernel.wasmer")
        .env(
            "SYNC_WEB_WASMER_KERNEL_SHA256",
            "0000000000000000000000000000000000000000000000000000000000000000",
        )
        .output()
        .expect("journal-sdk with invalid AOT");
    assert_eq!(invalid.status.code(), Some(78));
    assert!(!invalid_database.exists(), "invalid health created Journal database");
}

#[test]
fn evaluator_health_bypasses_installed_record_dispatch_on_reopen() {
    let database = temporary_database("installed-health");
    let code = "(lambda (state) (lambda (query) (if (pair? query) (list state 'installed-ok) (error 'wrong-type-arg \"installed interface requires pair\"))))";
    let bytes = code
        .bytes()
        .map(|byte| byte.to_string())
        .collect::<Vec<_>>()
        .join(" ");
    let install = format!(
        "(begin (set! *sync-state* (sync-cons #u({bytes}) (sync-cdr *sync-state*))) #t)"
    );
    let first = journal_sdk()
        .args(["--database", database.to_str().unwrap(), "--evaluate", &install])
        .output()
        .expect("install rejecting record");
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&first.stdout).trim(), "#t");

    let reopen = journal_sdk()
        .args([
            "--database",
            database.to_str().unwrap(),
            "--evaluate",
            "(quote (health))",
        ])
        .output()
        .expect("reopen installed record");
    assert!(
        reopen.status.success(),
        "{}",
        String::from_utf8_lossy(&reopen.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&reopen.stdout).trim(), "installed-ok");
    assert!(
        String::from_utf8_lossy(&reopen.stderr)
            .contains("wasmer-runtime-attestation evaluator=wasmer-nofuel")
    );
    fs::remove_dir_all(database).expect("remove test database");
}

#[cfg(feature = "embedded-ledger")]
#[test]
fn ledger_installs_fresh_and_reopens_with_verified_aot() {
    let database = temporary_database("ledger-health");
    for phase in ["fresh", "reopen"] {
        assert_ledger_control(&ledger_control_probe(&database), phase);
    }
    fs::remove_dir_all(database).expect("remove Ledger test database");
}

#[cfg(feature = "embedded-ledger")]
#[test]
fn ledger_fails_closed_without_verified_aot() {
    let missing_database = temporary_database("ledger-missing-aot");
    let missing = ledger()
        .args(["--database", missing_database.to_str().unwrap(), "--evaluate", "#t"])
        .env_remove("SYNC_WEB_WASMER_KERNEL")
        .env_remove("SYNC_WEB_WASMER_KERNEL_SHA256")
        .output()
        .expect("ledger without AOT");
    assert_eq!(missing.status.code(), Some(78));
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("Journal request evaluator unavailable")
    );
    assert!(!missing_database.exists(), "failed health created Ledger database");
    assert_ledger_control(
        &ledger_control_probe(&missing_database),
        "same-database recovery after missing AOT",
    );
    fs::remove_dir_all(&missing_database).expect("remove recovered Ledger database");

    let invalid_database = temporary_database("ledger-invalid-aot");
    let invalid = ledger()
        .args(["--database", invalid_database.to_str().unwrap(), "--evaluate", "#t"])
        .env("SYNC_WEB_WASMER_KERNEL", "/missing/kernel.wasmer")
        .env(
            "SYNC_WEB_WASMER_KERNEL_SHA256",
            "0000000000000000000000000000000000000000000000000000000000000000",
        )
        .output()
        .expect("ledger with invalid AOT");
    assert_eq!(invalid.status.code(), Some(78));
    assert!(!invalid_database.exists(), "invalid health created Ledger database");
    assert_ledger_control(
        &ledger_control_probe(&invalid_database),
        "same-database recovery after invalid AOT",
    );
    fs::remove_dir_all(invalid_database).expect("remove recovered Ledger database");
}

#[test]
fn invalid_leaf_limit_cannot_bypass_required_aot_health() {
    assert_invalid_leaf_limit_cannot_bypass_health("journal", journal_sdk());
}

#[cfg(feature = "embedded-ledger")]
#[test]
fn ledger_invalid_leaf_limit_cannot_bypass_required_aot_health() {
    assert_invalid_leaf_limit_cannot_bypass_health("ledger", ledger());
}

fn assert_invalid_leaf_limit_cannot_bypass_health(name: &str, mut command: Command) {
    let database = temporary_database(&format!("{name}-leaf-bypass"));
    let output = command
        .args(["--database", database.to_str().unwrap(), "--evaluate", "#t"])
        .env_remove("SYNC_WEB_WASMER_KERNEL")
        .env_remove("SYNC_WEB_WASMER_KERNEL_SHA256")
        .env("SYNC_WEB_MAX_LEAF_BYTES", "not-a-number")
        .output()
        .expect("invalid leaf limit with missing AOT");
    assert_eq!(output.status.code(), Some(78), "{name}");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("Journal request evaluator unavailable"),
        "{name}"
    );
    assert!(!database.exists(), "{name}: failed health created database");
}

#[test]
fn minimum_leaf_cap_rejects_before_creation_and_supports_reopen() {
    let database = temporary_database("journal-minimum-leaf-cap");
    let evaluate = |cap: &str| {
        journal_sdk()
            .arg("--database")
            .arg(&database)
            .args(["--evaluate", "(+ 1 2)"])
            .env("SYNC_WEB_MAX_LEAF_BYTES", cap)
            .output()
            .expect("journal-sdk with configured leaf cap")
    };
    let rejected = evaluate("1023");
    assert_eq!(
        String::from_utf8_lossy(&rejected.stdout).trim(),
        "(error 'configuration-error \"SYNC_WEB_MAX_LEAF_BYTES must be between 1024 and 67108864\")"
    );
    assert!(!database.exists(), "invalid cap created the database");

    for phase in ["fresh", "reopen"] {
        let output = evaluate("1024");
        assert!(
            output.status.success(),
            "{phase}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "3", "{phase}");
        assert!(database.is_dir(), "{phase}: database missing");
    }
    fs::remove_dir_all(database).expect("remove test database");
}

#[test]
fn legacy_evaluator_selector_cannot_select_native_requests() {
    let output = journal_sdk()
        .arg("--evaluate")
        .arg("(+ 1 2)")
        .env("SYNC_WEB_EVALUATOR", "native")
        .output()
        .expect("journal-sdk with ignored legacy selector");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "3");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("wasmer-runtime-attestation evaluator=wasmer-nofuel")
    );
}
