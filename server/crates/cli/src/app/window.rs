//! The windows of the app, its own and the one with the screens of the server: whether they are
//! up, and moving them.
use super::*;
use muselens_language::say;

impl App<'_> {
    pub(super) async fn window(&self) -> Done {
        let mut found = channel::ask(self.folder, json!({"ask": "window"})).await?;
        let window = found["window"].take();
        self.out.tell(&json!({"window": window}), || said(&window));
        Ok(())
    }
    pub(super) async fn move_window(&self, what: Window) -> Done {
        let (ask, words) = if what == Window::Open {
            ("open", say!("The window was opened."))
        } else {
            ("minimize", say!("All windows were minimized."))
        };
        channel::ask(self.folder, json!({"ask": ask})).await?;
        self.out.tell(&json!({"done": true}), || words.into());
        Ok(())
    }
}

fn said(window: &Value) -> String {
    let server = &window["server_screen"];
    let left = |of: &Value| of["seconds_left"].as_u64();
    let own = match (window["open"] == true, left(window)) {
        (false, _) if server["open"] == true => say!("The main window is minimized.").into(),
        (false, _) => say!("The window is minimized.").into(),
        (true, None) => say!("The window is open.").into(),
        (true, Some(left)) => {
            say!(
                "The window is open. When it is not used, it minimizes in {left} seconds.",
                left
            )
        }
    };
    let server = match (server["open"] == true, left(server)) {
        (false, _) => return own,
        (true, None) => say!("The window with the server screens is open.").into(),
        (true, Some(left)) => say!(
            "The window with the server screens is open. When it is not used, it minimizes in {left} seconds.",
            left
        ),
    };
    format!("{own}\n{server}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_tells_of_each_window_that_is_open() {
        let closed = json!({"open": false, "server_screen": {"open": false}});
        assert_eq!(said(&closed), "창이 최소화되어 있습니다.");
        let own = json!({"open": true, "server_screen": {"open": false}});
        assert_eq!(said(&own), "창이 열려 있습니다.");
        let server = json!({"open": false, "server_screen": {"open": true, "seconds_left": 42}});
        assert_eq!(
            said(&server),
            "본 창은 최소화되어 있습니다.\n서버 화면 창이 열려 있습니다. 쓰지 않으면 42초 뒤에 최소화합니다."
        );
    }
}
