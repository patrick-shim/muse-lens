#[tokio::main]
async fn main() -> std::process::ExitCode {
    let out = muselens_cli::Out::to(Box::new(std::io::stdout()));
    muselens_cli::run(std::env::args_os(), out).await.into()
}
