#[tokio::main]
async fn main() -> std::process::ExitCode {
    muselens_http::startup::main_entry(false).await
}
