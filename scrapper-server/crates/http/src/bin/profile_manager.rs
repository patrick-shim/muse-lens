#[tokio::main]
async fn main() -> std::process::ExitCode {
    scrapper_http::startup::main_entry(false).await
}
