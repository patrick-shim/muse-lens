//! `log-sending`: what of this computer goes into the log of the server.
use super::{App, Switch};
use crate::outcome::{Done, Exit, Failure};
use serde_json::{Value, json};

/// Without a wish it only shows how it is.
pub(super) async fn log_sending(
    app: &App<'_>,
    state: Option<Switch>,
    level: Option<String>,
    keep_mb: Option<String>,
) -> Done {
    if state.is_some() || level.is_some() || keep_mb.is_some() {
        let mut command = json!({"type": "log-sending"});
        if let Some(state) = state {
            command["on"] = json!(state == Switch::On);
        }
        if let Some(level) = level {
            command["level"] = json!(level);
        }
        if let Some(size) = keep_mb.and_then(|size| size.parse::<u32>().ok()) {
            command["keep_mb"] = json!(size);
        }
        app.command(command).await?;
    }
    let logs = app.view().await?["logs"].take();
    if logs.is_null() {
        return Err(Failure::new(
            Exit::Refused,
            "not_known",
            "앱이 아직 준비 중이거나, 기록을 서버로 보내지 않는 버전입니다.",
        ));
    }
    app.out.tell(&json!({"logs": logs}), || words(&logs));
    Ok(())
}

fn words(logs: &Value) -> String {
    if logs["on"] != true {
        return "기록을 서버로 보내지 않습니다. 이 컴퓨터에만 남습니다.".into();
    }
    let how = match logs["state"].as_str() {
        Some("sent") => "보내고 있습니다",
        Some("old_server") => "서버가 아직 기록을 받지 않는 버전입니다. 30분마다 다시 봅니다",
        Some("busy") => "서버가 지금은 받지 않습니다. 조금 뒤 다시 보냅니다",
        Some("no_answer") => "서버에 닿지 않습니다. 모아 두었다가 다시 보냅니다",
        _ => "곧 보냅니다",
    };
    let waiting = logs["waiting_bytes"].as_u64().unwrap_or_default();
    let mut lines = vec![
        format!("기록 보내기  {how}"),
        format!(
            "정도         {} 이상",
            logs["level"].as_str().unwrap_or_default()
        ),
        format!(
            "모아 둔 것   {}KB (최대 {}MB)",
            waiting.div_ceil(1024),
            logs["keep_mb"]
        ),
    ];
    lines.push(
        if logs["arrives"] == true {
            "이 컴퓨터    경고와 오류, 오류 직전의 기록만 남깁니다"
        } else {
            "이 컴퓨터    모두 남깁니다. 중앙 기록에 도착하는 것이 확인되면 줄입니다"
        }
        .to_owned(),
    );
    if let Some(lost) = logs["lost"].as_u64().filter(|lost| *lost > 0) {
        lines.push(format!(
            "버린 것      {lost}줄. 다음에 보낼 때 서버에 알립니다"
        ));
    }
    // An app from before this does not say it.
    if let Some(refused) = logs["refused"].as_u64().filter(|refused| *refused > 0) {
        lines.push(format!(
            "거절된 것    {refused}줄 (앱을 켠 뒤). 서버가 읽고 받지 않았고, 다시 보내지 않습니다"
        ));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_waits_and_what_was_lost() {
        let logs = json!({"on":true,"state":"no_answer","level":"info","keep_mb":20,"waiting_bytes":2049,"lost":7,"refused":1400});
        let said = words(&logs);
        assert!(said.contains("닿지 않습니다") && said.contains("3KB (최대 20MB)"));
        assert!(said.contains("7줄") && said.contains("1400줄"), "{said}");
        assert!(said.contains("모두 남깁니다"));
        let arrives = words(&json!({"on":true,"state":"sent","lost":0,"arrives":true}));
        assert!(
            !arrives.contains("버린")
                && !arrives.contains("거절된")
                && arrives.contains("경고와 오류")
        );
        assert!(words(&json!({"on":false})).contains("이 컴퓨터에만"));
    }
}
