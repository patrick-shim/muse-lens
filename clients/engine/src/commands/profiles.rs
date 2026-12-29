//! `--profile-request`: one JSON request of the profile screen on stdin, one line back.
use muselens_client_engine::{base::strict_json, server::profile_admin};

/// Lines of the log come as one request of up to 256 KB. All others are small.
const MAXIMUM: usize = 264 * 1024;

#[tokio::main(flavor = "current_thread")]
pub async fn run() -> i32 {
    if std::env::args().count() != 2 {
        return 1;
    }
    let Some(request) = strict_json::asked::<profile_admin::Request>(MAXIMUM) else {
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
