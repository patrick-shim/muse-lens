//! The password of the administrator.
use super::{
    client::{Server, secret},
    routes,
};
use crate::outcome::{Done, Out};
use muselens_language::say;
use serde_json::json;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(clap::Subcommand)]
pub(super) enum Password {
    /// Change the password. All browsers are signed out, and connected computers stay
    /// connected
    Set {
        /// File with the new password of 14 characters or more. - for the standard input
        #[arg(long)]
        new_password_file: PathBuf,
    },
}

pub(super) async fn run(server: &Server, command: Password, out: &Out) -> Done {
    let Password::Set { new_password_file } = command;
    let new = secret(&new_password_file)?;
    // The one that signed in is the current one, so nobody has to give it twice.
    let current = server.credentials()?.password;
    let asked = json!({"request_id": Uuid::new_v4(), "current": current, "new": new});
    server
        .to(routes::PASSWORD_CHANGE)
        .json(asked)
        .done()
        .await?;
    out.tell(&json!({"changed": true}), || {
        say!("The password of the administrator was changed. Sign in again with the new one in your browsers.").to_owned()
    });
    Ok(())
}
