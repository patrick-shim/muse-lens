//! Which photos are kept.
use super::*;

pub(crate) fn chosen(choice: &Value) -> String {
    match choice.as_str() {
        Some("any_trace") => "any_trace: 사람이 조금이라도 보이면 저장".into(),
        Some("person") => "person: 사람이 분명할 때만 저장".into(),
        _ => text(choice),
    }
}
/// The line belongs to `any_trace` alone.
pub(crate) fn line(choice: Option<&str>, from: Option<f64>) -> Result<Option<f64>, Failure> {
    match from {
        Some(_) if choice != Some("any_trace") => {
            Err(Failure::usage("--from은 any_trace와 함께 쓰세요."))
        }
        Some(from) if !(0.0..=1.0).contains(&from) => {
            Err(Failure::usage("--from은 0과 1 사이의 숫자입니다."))
        }
        from => Ok(from),
    }
}

impl App<'_> {
    pub(super) async fn photo_choice(&self) -> Done {
        let view = self.view().await?;
        let choice = &view["choice"];
        if choice.is_null() {
            return Err(Failure::new(
                Exit::Refused,
                "not_known",
                "앱이 저장할 사진의 기준을 아직 알지 못합니다. 서버에 연결된 뒤 다시 하세요.",
            ));
        }
        self.out.tell(choice, || {
            format!(
                "{}{}\n최근 사진 {}장 가운데 any_trace는 {}장, person은 {}장 저장",
                chosen(&choice["choice"]),
                choice["note"]
                    .as_str()
                    .map(|note| format!("\n{note}"))
                    .unwrap_or_default(),
                choice["judged"]["all"],
                choice["judged"]["any_trace"],
                choice["judged"]["person"]
            )
        });
        Ok(())
    }
    pub(super) async fn choose_photos(&self, choice: Option<String>, from: Option<f64>) -> Done {
        let mut wanted = json!({"type": "photo-choice", "choice": choice});
        if let Some(from) = line(choice.as_deref(), from)? {
            wanted["from"] = json!(from);
        }
        self.command(wanted).await?;
        let view = self.view().await?;
        let choice = &view["choice"];
        self.out.tell(
            &json!({"done": true, "choice": choice, "run": view["run"]}),
            || match &choice["note"] {
                Value::Null => "했습니다. 다음 수집부터 적용됩니다.".into(),
                note => text(note),
            },
        );
        Ok(())
    }
}

/// The table of photos that were not taken.
pub(super) fn dropped(photos: &Value) -> String {
    show::table(
        &[
            ("점수", &|row| text(&row["score"])),
            ("프로필", &|row| text(&row["profile"])),
            ("포스트", &|row| text(&row["post"])),
            ("사진", &|row| text(&row["slide"])),
            ("본 때", &|row| text(&row["at"])),
            ("받기", &|row| {
                if row["asked"] == true {
                    "다음 수집 때"
                } else {
                    "-"
                }
                .to_owned()
            }),
            ("작은 그림", &|row| text(&row["file"])),
        ],
        photos.as_array().map_or(&[], Vec::as_slice),
    )
}
