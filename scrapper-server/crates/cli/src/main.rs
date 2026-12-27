#[tokio::main]
async fn main() -> std::process::ExitCode {
    let out = scrapper_cli::Out::to(Box::new(std::io::stdout()));
    scrapper_cli::run(std::env::args_os(), out).await.into()
}
