//! `log-sending`: what of this computer goes into the log of the server.
use super::{App, Switch};
use crate::outcome::{Done, Exit, Failure};
use muselens_language::say;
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
            say!("The app is still starting, or its version does not send logs to the server."),
        ));
    }
    app.out.tell(&json!({"logs": logs}), || words(&logs));
    Ok(())
}

fn words(logs: &Value) -> String {
    if logs["on"] != true {
        return say!("The logs are not sent to the server. They stay only on this computer.")
            .into();
    }
    let how = match logs["state"].as_str() {
        Some("sent") => say!("They are being sent"),
        Some("old_server") => say!(
            "The server is a version that does not take logs yet. It is asked again every 30 minutes"
        ),
        Some("busy") => say!("The server does not take them just now. They are sent again shortly"),
        Some("no_answer") => say!("The server cannot be reached. They are kept and sent later"),
        _ => say!("They are sent soon"),
    };
    let waiting = logs["waiting_bytes"].as_u64().unwrap_or_default();
    let mut lines = vec![
        say!("Sending logs   {how}", how),
        say!(
            "Level          {level} and above",
            level = logs["level"].as_str().unwrap_or_default()
        ),
        say!(
            "Kept           {size}KB (at most {most}MB)",
            size = waiting.div_ceil(1024),
            most = logs["keep_mb"]
        ),
    ];
    lines.push(
        if logs["arrives"] == true {
            say!("This computer  Keeps only warnings and errors, and the records just before an error")
        } else {
            say!("This computer  Keeps everything. It keeps less once the logs are known to arrive")
        }
        .to_owned(),
    );
    if let Some(lost) = logs["lost"].as_u64().filter(|lost| *lost > 0) {
        lines.push(say!(
            "Dropped        {lost} lines. The server is told with the next ones",
            lost
        ));
    }
    // An app from before this does not say it.
    if let Some(refused) = logs["refused"].as_u64().filter(|refused| *refused > 0) {
        lines.push(say!("Refused        {refused} lines since the app started. The server read them and did not take them, and they are not sent again", refused));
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
