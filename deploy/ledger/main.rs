use journal_sdk::{Config, JOURNAL};
use rand::{distributions::Alphanumeric, Rng};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

#[path = "../bootstrap.rs"]
mod bootstrap;

macro_rules! record {
    ($module:literal) => { include_str!(concat!("../../records/lisp/", $module, ".scm")) };
}

fn escape_scheme_string(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn database_has_content(path: &Path) -> bool {
    fs::read_dir(path)
        .map(|mut entries| entries.any(|entry| entry.is_ok()))
        .unwrap_or(false)
}

fn generate_secret() -> String {
    rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(48)
        .map(char::from)
        .collect()
}

fn local_secret(database: &str, filename: &str) -> String {
    if database.is_empty() {
        return generate_secret();
    }
    let parent = Path::new(database).parent().filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let path = parent.join(filename);
    match fs::read_to_string(&path) {
        Ok(secret) => return secret.trim().to_string(),
        Err(error) if error.kind() == ErrorKind::NotFound => {},
        Err(error) => panic!("failed to read local Ledger credential: {error}"),
    }
    fs::create_dir_all(parent).expect("failed to create Ledger state directory");
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(&path).expect("failed to create local Ledger credential");
    let secret = generate_secret();
    writeln!(file, "{secret}").expect("failed to write local Ledger credential");
    eprintln!("Generated local Ledger credential at {}", path.display());
    secret
}

fn install_expression(config: &Config, root_secret: &str, interface_secret: &str) -> String {
    let endpoint = if config.interface.is_empty() {
        String::new()
    } else {
        format!(" (interface-url \"{}\")", escape_scheme_string(&config.interface))
    };
    format!(
        "({} ((root-secret \"{}\") (interface-secret \"{}\"){endpoint}) {} '{} '{} '{} '{} '{} '{} '{} '{})",
        record!("control"), escape_scheme_string(root_secret), escape_scheme_string(interface_secret),
        record!("root"), record!("standard"), record!("map"), record!("linear-chain"),
        record!("ledger"), record!("federation"), record!("aliases"), record!("authorization"),
        record!("operation"),
    )
}

#[rocket::main]
async fn main() {
    let config = Config::new();
    let fresh = config.database.is_empty() || !database_has_content(Path::new(&config.database));
    bootstrap::run(config, |config| {
        if config.update_records {
            eprintln!("Fresh Ledger does not reinstall or migrate existing records");
            std::process::exit(2);
        }
        let root_secret = if config.secret.is_empty() {
            local_secret(&config.database, "ledger.secret")
        } else {
            config.secret.clone()
        };
        if fresh {
            let interface_secret = std::env::var("SYNC_WEB_INTERFACE_SECRET")
                .ok().filter(|value| !value.is_empty())
                .unwrap_or_else(|| local_secret(&config.database, "ledger.interface-secret"));
            let result = JOURNAL.evaluate(&install_expression(config, &root_secret, &interface_secret));
            if result != "\"Installed local Control\"" {
                eprintln!("Ledger installation failed");
                std::process::exit(1);
            }
        } else {
            let probe = format!(
                "(*call* \"{}\" (lambda (root) (and (sync-node? ((root 'get) '(root object ledger))) (byte-vector? ((root 'get) '(private control hooks))))))",
                escape_scheme_string(&root_secret)
            );
            if JOURNAL.evaluate(&probe) != "#t" {
                eprintln!("Existing database is not a fresh Control Ledger or Root authentication failed");
                std::process::exit(1);
            }
        }
        if config.step.is_empty() && config.period.is_finite() && config.period > 0.0 {
            config.step = format!("(*step* \"{}\" (scheduled))", escape_scheme_string(&root_secret));
        }
    }).await;
}
