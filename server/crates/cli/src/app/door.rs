//! The running app, and the longer talks with it.
use super::*;

/// The running app.
pub(super) struct App<'a> {
    pub(super) folder: &'a Path,
    pub(super) out: &'a Out,
}
impl Door for App<'_> {
    async fn ask(&self, ask: Ask, body: Option<Value>) -> Result<Value, Failure> {
        let (method, path) = match ask {
            Ask::Find(query) => ("GET", query),
            Ask::Add => ("POST", String::new()),
            Ask::Edit(id) => ("PUT", format!("/{id}")),
            Ask::Skipped(id, query) => ("GET", format!("/{id}/skipped{query}")),
            Ask::Retry(id) => ("POST", format!("/{id}/skipped/retry")),
            Ask::Step(id, step) => {
                let step = match step {
                    Step::Pause => "pause",
                    Step::Resume => "resume",
                    Step::Archive => "archive",
                    Step::Restore => "restore",
                    Step::Priority => "priority",
                };
                ("POST", format!("/{id}/{step}"))
            }
        };
        let mut request = json!({"method": method, "path": path});
        if let Some(body) = body {
            request["body"] = body;
        }
        let request = json!({"ask": "profiles", "request": request});
        let mut reply = channel::ask(self.folder, request).await?;
        let mut answer = reply["answer"].take();
        match answer["status"].as_u64() {
            Some(200..300) => Ok(answer["body"].take()),
            None | Some(0 | 502..=504) => Err(Failure::away("앱이 서버에 닿지 못했습니다.")),
            Some(_) => {
                let code = answer["body"]["code"].as_str().unwrap_or("refused");
                let message = match code {
                    "app_not_connected" => "앱이 아직 서버에 연결되지 않았습니다.",
                    "app_refused" => "서버가 이 앱의 연결을 받아들이지 않습니다.",
                    "server_too_old" => "서버가 이 요청을 모르는 옛 버전입니다.",
                    _ => answer["body"]["message"]
                        .as_str()
                        .unwrap_or("서버가 받아들이지 않았습니다."),
                };
                Err(Failure::new(Exit::Refused, code, message).with(json!({"answer": answer})))
            }
        }
    }
}
pub(super) fn code(file: &Path) -> Result<String, Failure> {
    let mut code = String::new();
    let read = if file.as_os_str() == "-" {
        std::io::stdin().read_to_string(&mut code)
    } else {
        std::fs::File::open(file).and_then(|mut file| file.read_to_string(&mut code))
    };
    read.map_err(|error| {
        Failure::usage(format!(
            "연결 코드를 읽지 못했습니다: {}",
            crate::shared::show::why(&error)
        ))
    })?;
    Ok(code.trim().to_owned())
}
