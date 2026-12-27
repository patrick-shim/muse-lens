//! Native archive verification/publication process.
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let arguments = match scrapper_media::worker::command_arguments(std::env::args_os().skip(1)) {
        Ok(arguments) => arguments,
        Err(error) => {
            eprintln!("{}", scrapper_media::worker::runtime_failure_event(&error));
            std::process::exit(2);
        }
    };
    let healthcheck = match arguments.as_slice() {
        [] => false,
        [value] if value == "--healthcheck" => true,
        _ => {
            eprintln!("{}", scrapper_media::worker::invalid_command_event());
            std::process::exit(2);
        }
    };
    if let Err(error) = scrapper_media::worker::run(healthcheck).await {
        eprintln!("{}", scrapper_media::worker::runtime_failure_event(&error));
        std::process::exit(1);
    }
}
