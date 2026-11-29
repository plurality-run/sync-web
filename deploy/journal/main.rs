#[path = "../bootstrap.rs"]
mod bootstrap;

#[rocket::main]
async fn main() {
    bootstrap::run(journal_sdk::Config::new(), |_| {}).await;
}
