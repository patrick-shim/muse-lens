//! `--profile-request`: one JSON request of the profile screen on stdin, one line back.
use muselens_client_engine::{profile_admin, strict_json};
use std::io::Read;

const MAXIMUM: usize = 16_384;

#[tokio::main(flavor = "current_thread")]
pub async fn run() -> i32 {
    if std::env::args().count() != 2 {
        return 1;
    }
    let mut bytes = Vec::new();
    let read = std::io::stdin()
        .take(MAXIMUM as u64 + 1)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.len() > MAXIMUM {
        return 1;
    }
    let Some(request) = strict_json::parse(&bytes, MAXIMUM)
        .ok()
        .and_then(|value| serde_json::from_value::<profile_admin::Request>(value).ok())
    else {
        return 1;
    };
    match profile_admin::answer(&request).await {
        Ok(answer) => {
            println!("{answer}");
            0
        }
        Err(_) => 1,
    }
}
