//! Which photos are kept.
use super::*;
use muselens_language::say;

pub(crate) fn chosen(choice: &Value) -> String {
    match choice.as_str() {
        Some("any_trace") => say!("any_trace: saved when any trace of a person shows").into(),
        Some("person") => say!("person: saved only when a person is clear").into(),
        _ => text(choice),
    }
}
/// The line belongs to `any_trace` alone.
pub(crate) fn line(choice: Option<&str>, from: Option<f64>) -> Result<Option<f64>, Failure> {
    match from {
        Some(_) if choice != Some("any_trace") => {
            Err(Failure::usage(say!("Use --from together with any_trace.")))
        }
        Some(from) if !(0.0..=1.0).contains(&from) => {
            Err(Failure::usage(say!("--from is a number between 0 and 1.")))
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
                say!(
                    "The app does not know yet which photos to save. Try again once it is connected to the server."
                ),
            ));
        }
        self.out.tell(choice, || {
            say!("{choice}{note}\nOf the last {seen} photos, any_trace saves {trace} and person {person}", choice = chosen(&choice["choice"]), note = choice["note"]
                    .as_str()
                    .map(|note| format!("\n{note}"))
                    .unwrap_or_default(), seen = choice["judged"]["all"], trace = choice["judged"]["any_trace"], person = choice["judged"]["person"])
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
                Value::Null => say!("Done. It counts from the next collection.").into(),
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
            (say!("Score"), &|row| text(&row["score"])),
            (say!("Profile"), &|row| text(&row["profile"])),
            (say!("Post"), &|row| text(&row["post"])),
            (say!("Photo"), &|row| text(&row["slide"])),
            (say!("Seen at"), &|row| text(&row["at"])),
            (say!("Save"), &|row| {
                if row["asked"] == true {
                    say!("With the next collection")
                } else {
                    "-"
                }
                .to_owned()
            }),
            (say!("Small picture"), &|row| text(&row["file"])),
        ],
        photos.as_array().map_or(&[], Vec::as_slice),
    )
}
