//! The password of the administrator.
use super::{
    client::{Server, secret},
    routes,
};
use crate::outcome::{Done, Out};
use serde_json::json;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(clap::Subcommand)]
pub(super) enum Password {
    /// 새 비밀번호로 바꾸기. 모든 브라우저에서 로그인이 끝나고, 연결된 컴퓨터는 그대로입니다
    Set {
        /// 새 비밀번호가 든 파일. 14자 이상. -는 표준 입력입니다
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
        "관리자 비밀번호를 바꿨습니다. 브라우저에서는 새 비밀번호로 다시 로그인하세요.".to_owned()
    });
    Ok(())
}
