//! Reading what the program that writes captions answers.
use super::*;

fn bounded(text: &str) -> Result<&str> {
    match text.len() {
        0 => Err(Failure::InvalidCaption("format_empty")),
        1..=4096 => Ok(text),
        _ => Err(Failure::InvalidCaption("format_long")),
    }
}
pub(super) async fn whole(mut response: reqwest::Response) -> Result<Value> {
    let mut buf = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| Failure::TemporarilyUnavailable)?
    {
        if buf.len() + chunk.len() > 65536 {
            return Err(Failure::Incompatible);
        }
        buf.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&buf).map_err(|_| Failure::Incompatible)
}
/// The same answer as in one piece: the last piece with the text of all of them.
pub(super) async fn pieces(mut response: reqwest::Response, watch: Watch<'_>) -> Result<Value> {
    let mut size = 0;
    let mut line = Vec::new();
    let mut text = String::new();
    let mut last = Value::Null;
    let mut take = |line: &[u8]| -> Result<()> {
        if line.trim_ascii().is_empty() {
            return Ok(());
        }
        let piece: Value = serde_json::from_slice(line).map_err(|_| Failure::Incompatible)?;
        if last["done"] == true || !piece["error"].is_null() {
            return Err(Failure::Incompatible);
        }
        if let Some(more) = piece["message"]["content"]
            .as_str()
            .filter(|s| !s.is_empty())
        {
            text.push_str(more);
            watch(&text);
        }
        last = piece;
        Ok(())
    };
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| Failure::TemporarilyUnavailable)?
    {
        size += chunk.len();
        if size > MOST_PIECES {
            return Err(Failure::Incompatible);
        }
        for byte in chunk {
            if byte == b'\n' {
                take(&line)?;
                line.clear();
            } else {
                line.push(byte);
            }
        }
    }
    take(&line)?;
    if last["done"] != true {
        return Err(Failure::Incompatible);
    }
    last["message"]["content"] = Value::String(text);
    Ok(last)
}

impl Settings {
    pub(crate) fn parse(&self, doc: &Value) -> Result<String> {
        Some(self.answer(doc)?.trim())
            .filter(|t| clean(t, 4096))
            .map(String::from)
            .ok_or(Failure::Incompatible)
    }
    pub(crate) fn response_text(&self, doc: &Value, archive: bool) -> Result<String> {
        if archive && self.provider == Provider::Ollama && self.training_recipe() {
            if doc["done"] != true || !doc["error"].is_null() {
                return Err(Failure::Incompatible);
            }
            if doc["message"]["content"]
                .as_str()
                .is_some_and(|s| s.trim().is_empty())
            {
                return Err(Failure::InvalidCaption("format_empty"));
            }
            if doc["done_reason"] == "length" {
                return Err(Failure::InvalidCaption("format_length_limit"));
            }
            if doc["done_reason"] != "stop" {
                return Err(Failure::Incompatible);
            }
        }
        if archive
            && self.provider == Provider::Ollama
            && self.prompt_revision == muselens_core::captions::training::PAIR_REVISION
            && self.training_recipe()
        {
            // Newlines between JSON fields are legal. Check the decoded
            // strings for control characters, not the serialized object.
            let raw = doc["message"]["content"]
                .as_str()
                .ok_or(Failure::Incompatible)?;
            return paired_caption(bounded(raw)?);
        }
        if archive && self.training_recipe() {
            // Its form is looked at as a whole, line breaks included.
            return bounded(self.answer(doc)?.trim()).map(String::from);
        }
        self.parse(doc)
    }
}
