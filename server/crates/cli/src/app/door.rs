//! The running app, and the longer talks with it.
use super::*;
use muselens_language::say;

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
            None | Some(0 | 502..=504) => {
                Err(Failure::away(say!("The app could not reach the server.")))
            }
            Some(_) => {
                let code = answer["body"]["code"].as_str().unwrap_or("refused");
                let message = match code {
                    "app_not_connected" => say!("The app is not connected to a server yet."),
                    "app_refused" => say!("The server does not accept the connection of this app."),
                    "server_too_old" => {
                        say!("The server is an older version that does not know this request.")
                    }
                    _ => answer["body"]["message"]
                        .as_str()
                        .unwrap_or(say!("The server did not accept it.")),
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
        Failure::usage(say!(
            "The connection code could not be read: {why}",
            why = crate::shared::show::why(&error)
        ))
    })?;
    Ok(code.trim().to_owned())
}
