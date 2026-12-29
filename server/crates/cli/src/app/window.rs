//! The window of the app: whether it is up, and moving it.
use super::*;

impl App<'_> {
    pub(super) async fn window(&self) -> Done {
        let mut found = channel::ask(self.folder, json!({"ask": "window"})).await?;
        let window = found["window"].take();
        self.out.tell(&json!({"window": window}), || {
            match (window["open"] == true, window["seconds_left"].as_u64()) {
                (false, _) => "창이 최소화되어 있습니다.".into(),
                (true, None) => "창이 열려 있습니다.".into(),
                (true, Some(left)) => {
                    format!("창이 열려 있습니다. 쓰지 않으면 {left}초 뒤에 최소화합니다.")
                }
            }
        });
        Ok(())
    }
    pub(super) async fn move_window(&self, what: Window) -> Done {
        let (ask, words) = if what == Window::Open {
            ("open", "창을 열었습니다.")
        } else {
            ("minimize", "창을 최소화했습니다.")
        };
        channel::ask(self.folder, json!({"ask": ask})).await?;
        self.out.tell(&json!({"done": true}), || words.into());
        Ok(())
    }
}
