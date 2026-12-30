//! The windows of the app, its own and the one with the screens of the server: whether they are
//! up, and moving them.
use super::*;

impl App<'_> {
    pub(super) async fn window(&self) -> Done {
        let mut found = channel::ask(self.folder, json!({"ask": "window"})).await?;
        let window = found["window"].take();
        self.out.tell(&json!({"window": window}), || said(&window));
        Ok(())
    }
    pub(super) async fn move_window(&self, what: Window) -> Done {
        let (ask, words) = if what == Window::Open {
            ("open", "창을 열었습니다.")
        } else {
            ("minimize", "창을 모두 최소화했습니다.")
        };
        channel::ask(self.folder, json!({"ask": ask})).await?;
        self.out.tell(&json!({"done": true}), || words.into());
        Ok(())
    }
}

fn said(window: &Value) -> String {
    let one = |name: &str, of: &Value| {
        let left = of["seconds_left"].as_u64();
        let until = left.map(|left| format!(" 쓰지 않으면 {left}초 뒤에 최소화합니다."));
        (of["open"] == true)
            .then(|| format!("{name}이 열려 있습니다.{}", until.unwrap_or_default()))
    };
    let own = one("창", window);
    match one("서버 화면 창", &window["server_screen"]) {
        None => own.unwrap_or_else(|| "창이 최소화되어 있습니다.".into()),
        Some(server) => {
            let own = own.unwrap_or_else(|| "본 창은 최소화되어 있습니다.".into());
            format!("{own}\n{server}")
        }
    }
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
