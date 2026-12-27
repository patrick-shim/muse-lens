//! One caption destination and the exact request sent to it.
use crate::{
    failure::{Failure, Result},
    text::{clean, paired_caption, training_text},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;
use url::{Host, Url};

pub const LORA_PROMPT: &str = scrapper_core::training::PROMPT;

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Ollama,
    OpenAiCompatible,
    Foundry,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub provider: Provider,
    /// Full image chat endpoint. Credentials are never part of the URL.
    pub endpoint: String,
    pub model: String,
    pub prompt: String,
    pub prompt_revision: String,
    pub max_attempts: u8,
    pub timeout_seconds: u16,
    /// Set only by the native automatic adapter after exact approval and discovery.
    #[serde(skip)]
    pub approved_ollama: Option<String>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Recipe {
    Original,
    Compact,
    Pair,
}

/// Hears the text of a caption as far as it is written. Only Ollama tells it on the way.
pub type Watch<'a> = &'a mut (dyn FnMut(&str) + Send);
/// Far more than an answer of the longest caption in pieces.
const MOST_PIECES: usize = 1024 * 1024;

pub const ARCHIVE_LOCAL: &str = "http://127.0.0.1:11434";
impl Settings {
    pub fn training_recipe(&self) -> bool {
        use scrapper_core::training::{
            COMPACT_PROMPT, COMPACT_REVISION, PAIR_PROMPT, PAIR_REVISION, REVISION,
        };
        (self.prompt_revision == REVISION && self.prompt == LORA_PROMPT)
            || (self.provider == Provider::Ollama
                && self.prompt_revision == COMPACT_REVISION
                && self.prompt == COMPACT_PROMPT)
            || (self.provider == Provider::Ollama
                && self.prompt_revision == PAIR_REVISION
                && self.prompt == PAIR_PROMPT)
    }
    pub fn endpoint(&self) -> Result<(Url, bool)> {
        self.validated_endpoint(false)
    }
    pub(crate) fn validated_endpoint(&self, archive: bool) -> Result<(Url, bool)> {
        let invalid = Failure::InvalidSettings;
        if !clean(&self.endpoint, 2048)
            || !clean(&self.model, 128)
            || !clean(&self.prompt_revision, 80)
            || !clean(&self.prompt, 4096)
            || !(1..=5).contains(&self.max_attempts)
            || !(5..=300).contains(&self.timeout_seconds)
        {
            return Err(invalid);
        }
        let url = Url::parse(&self.endpoint).map_err(|_| Failure::InvalidSettings)?;
        let local = match url.host() {
            Some(Host::Ipv4(ip)) => ip.is_loopback(),
            Some(Host::Ipv6(ip)) => ip.is_loopback(),
            Some(Host::Domain(_)) => false,
            None => return Err(invalid),
        };
        let route = if self.provider == Provider::Ollama {
            "/api/chat"
        } else {
            "/chat/completions"
        };
        let approved_lan = (archive
            || self.approved_ollama.as_deref() == Some(self.endpoint.as_str()))
            && url.scheme() == "http"
            && matches!(url.host(),Some(Host::Ipv4(ip)) if ip.is_private())
            && self.training_recipe();
        if !(url.scheme() == "https" || (local && url.scheme() == "http") || approved_lan)
            || !url.path().ends_with(route)
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.as_str() != self.endpoint
        {
            return Err(invalid);
        }
        Ok((url, local))
    }
    pub fn key(&self) -> Result<String> {
        // A revision identifies settings; it never grants transport permission.
        // Native automatic approval is ephemeral and excluded from persisted JSON.
        self.validated_endpoint(true)?;
        Ok(hex::encode(Sha256::digest(
            serde_json::to_vec(self).map_err(|_| Failure::InvalidSettings)?,
        )))
    }
    pub(crate) fn body(&self, mime: &str, bytes: &[u8]) -> Result<Value> {
        if !matches!(mime, "image/jpeg" | "image/png" | "image/webp")
            || bytes.is_empty()
            || bytes.len() > 20 * 1024 * 1024
        {
            return Err(Failure::Incompatible);
        }
        let encoded = STANDARD.encode(bytes);
        Ok(match self.provider {
            Provider::Ollama if self.training_recipe() => {
                let mut payload = json!({"model":self.model,"stream":false,"think":false,
                       "options":{"temperature":0.2,"num_predict":240},
                       "messages":[{"role":"user","content":self.prompt,"images":[encoded]}]});
                if self.prompt_revision == scrapper_core::training::PAIR_REVISION {
                    payload["format"] = json!({"type":"object","properties":{"subject":{"type":"string"},"setting":{"type":"string"}},"required":["subject","setting"],"additionalProperties":false});
                }
                payload
            }
            Provider::Ollama => {
                json!({"model":self.model,"stream":false,"messages":[{"role":"user","content":self.prompt,"images":[encoded]}]})
            }
            _ => json!({"model":self.model,"stream":false,"messages":[{"role":"user","content":[
              {"type":"text","text":self.prompt},{"type":"image_url","image_url":{"url":format!("data:{mime};base64,{encoded}")}}]}]}),
        })
    }
    /// The text of an answer that came to its end.
    fn answer<'a>(&self, doc: &'a Value) -> Result<&'a str> {
        let text = match self.provider {
            Provider::Ollama if doc["done"] == true && doc["done_reason"] != "length" => {
                &doc["message"]["content"]
            }
            Provider::OpenAiCompatible | Provider::Foundry
                if doc["choices"][0]["finish_reason"] == "stop"
                    && doc["choices"][0]["message"]["refusal"].is_null() =>
            {
                &doc["choices"][0]["message"]["content"]
            }
            _ => return Err(Failure::Incompatible),
        };
        text.as_str().ok_or(Failure::Incompatible)
    }
    pub(crate) fn parse(&self, doc: &Value) -> Result<String> {
        Some(self.answer(doc)?.trim())
            .filter(|t| clean(t, 4096))
            .map(String::from)
            .ok_or(Failure::Incompatible)
    }
    /// Restricted to the private archive operator and its exact selected origin.
    pub async fn archive_training(
        provider: Provider,
        origin: &str,
        model: &str,
        key: Option<&str>,
        bytes: &[u8],
        recipe: Recipe,
        watch: Option<Watch<'_>>,
    ) -> Result<(String, Option<u64>)> {
        use scrapper_core::training::{
            COMPACT_PROMPT, COMPACT_REVISION, PAIR_PROMPT, PAIR_REVISION, REVISION,
        };
        if recipe != Recipe::Original && provider != Provider::Ollama {
            return Err(Failure::InvalidSettings);
        }
        let (prompt, revision) = match recipe {
            Recipe::Original => (LORA_PROMPT, REVISION),
            Recipe::Compact => (COMPACT_PROMPT, COMPACT_REVISION),
            Recipe::Pair => (PAIR_PROMPT, PAIR_REVISION),
        };
        let settings = Self {
            provider,
            endpoint: if provider == Provider::Ollama {
                format!("{origin}/api/chat")
            } else {
                origin.to_owned()
            },
            model: model.to_owned(),
            prompt: prompt.into(),
            prompt_revision: revision.into(),
            max_attempts: 3,
            timeout_seconds: 300,
            approved_ollama: None,
        };
        let mime = image_mime(bytes).ok_or(Failure::Incompatible)?;
        let (text, eval_ms) = settings
            .write(
                Some(&settings.endpoint),
                key,
                mime,
                bytes,
                true,
                // The pair is no text before it is whole.
                watch.filter(|_| recipe != Recipe::Pair),
            )
            .await?;
        Ok((
            if recipe == Recipe::Pair {
                text
            } else {
                training_text(&text)?
            },
            eval_ms,
        ))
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
            && self.prompt_revision == scrapper_core::training::PAIR_REVISION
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
    /// For a server-claimed image only. The native host owns approval and keys.
    /// Never retry a POST internally, follow redirects or return provider bodies on errors.
    pub async fn generate(
        &self,
        approved_endpoint: Option<&str>,
        key: Option<&str>,
        mime: &str,
        image: &[u8],
    ) -> Result<String> {
        self.generate_measured(approved_endpoint, key, mime, image, false)
            .await
            .map(|(text, _)| text)
    }
    pub async fn generate_measured(
        &self,
        approved_endpoint: Option<&str>,
        key: Option<&str>,
        mime: &str,
        image: &[u8],
        archive: bool,
    ) -> Result<(String, Option<u64>)> {
        self.write(approved_endpoint, key, mime, image, archive, None)
            .await
            .map_err(|failure| match failure {
                // Only the archive program makes a difference.
                Failure::NotSent => Failure::TemporarilyUnavailable,
                other => other,
            })
    }
    async fn write(
        &self,
        approved_endpoint: Option<&str>,
        key: Option<&str>,
        mime: &str,
        image: &[u8],
        archive: bool,
        watch: Option<Watch<'_>>,
    ) -> Result<(String, Option<u64>)> {
        let (url, local) = self.validated_endpoint(archive)?;
        if !local
            && (approved_endpoint != Some(self.endpoint.as_str())
                || key.is_some() && url.scheme() != "https")
        {
            return Err(Failure::ConsentRequired);
        }
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .tls_built_in_root_certs(url.scheme() == "https")
            .timeout(Duration::from_secs(self.timeout_seconds.into()))
            .build()
            .map_err(|_| Failure::InvalidSettings)?;
        let mut request = client.post(url);
        if let Some(key) = key {
            if !clean(key, 4096) {
                return Err(Failure::NotAuthorized);
            }
            request = if self.provider == Provider::Foundry {
                request.header("api-key", key)
            } else {
                request.bearer_auth(key)
            };
        }
        let watch = watch.filter(|_| self.provider == Provider::Ollama);
        let mut question = self.body(mime, image)?;
        question["stream"] = json!(watch.is_some());
        let started = std::time::Instant::now();
        let response = request
            .header("Content-Type", "application/json")
            .body(serde_json::to_vec(&question).map_err(|_| Failure::Incompatible)?)
            .send()
            .await
            .map_err(|e| {
                if e.is_connect() {
                    Failure::NotSent
                } else {
                    Failure::TemporarilyUnavailable
                }
            })?;
        match response.status().as_u16() {
            200 => (),
            401 | 403 => return Err(Failure::NotAuthorized),
            429 => return Err(Failure::NotSent),
            408 | 500..=599 => return Err(Failure::TemporarilyUnavailable),
            _ => return Err(Failure::Incompatible),
        }
        let doc = match watch {
            Some(watch) => pieces(response, watch).await?,
            None => whole(response).await?,
        };
        // Compare the same quantity as the warm fixture, including network time.
        // Missing provider timing cannot authorize an invented performance sample.
        let warm_ms = doc["load_duration"]
            .as_u64()
            .and_then(|ns| {
                started
                    .elapsed()
                    .checked_sub(std::time::Duration::from_nanos(ns))
            })
            .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
            .filter(|ms| (1..=300_000).contains(ms));
        Ok((self.response_text(&doc, archive)?, warm_ms))
    }
}

fn bounded(text: &str) -> Result<&str> {
    match text.len() {
        0 => Err(Failure::InvalidCaption("format_empty")),
        1..=4096 => Ok(text),
        _ => Err(Failure::InvalidCaption("format_long")),
    }
}

async fn whole(mut response: reqwest::Response) -> Result<Value> {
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
async fn pieces(mut response: reqwest::Response, watch: Watch<'_>) -> Result<Value> {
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

pub fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    let mime = if bytes.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else {
        return None;
    };
    Some(mime)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{paired_caption, training_text};
    use serde_json::{Value, json};

    fn config(provider: Provider) -> Settings {
        Settings {
            provider,
            endpoint: if provider == Provider::Ollama {
                "http://127.0.0.1:11434/api/chat"
            } else {
                "https://example.invalid/v1/chat/completions"
            }
            .into(),
            model: "local-vision".into(),
            prompt: LORA_PROMPT.into(),
            prompt_revision: "v1".into(),
            max_attempts: 2,
            timeout_seconds: 10,
            approved_ollama: None,
        }
    }

    async fn model(status: u16, payload: String) -> (Settings, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut cfg = config(Provider::Ollama);
        cfg.endpoint = format!("http://{}/api/chat", socket.local_addr().unwrap());
        let mock = tokio::spawn(async move {
            let (mut stream, _) = socket.accept().await.unwrap();
            let mut request = Vec::new();
            loop {
                assert!(request.len() < 8192);
                assert!(stream.read_buf(&mut request).await.unwrap() > 0);
                if request
                    .windows(4)
                    .position(|part| part == b"\r\n\r\n")
                    .is_some_and(|n| serde_json::from_slice::<Value>(&request[n + 4..]).is_ok())
                {
                    break;
                }
            }
            assert!(request.starts_with(b"POST /api/chat HTTP/1.1"));
            let response = format!(
                "HTTP/1.1 {status} Test\r\nLocation: /elsewhere\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                payload.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        });

        (cfg, mock)
    }

    #[test]
    fn archive_wrapper_keeps_only_the_valid_description() {
        let photo = "A person in a red jacket sits on a park bench. The light falls through green leaves onto the stone path.";
        for answer in [
            photo.to_owned(),
            format!("Caption: \"{photo}\""),
            format!("“{photo}”"),
            format!("This image shows a {}", &photo[2..]),
        ] {
            assert_eq!(training_text(&answer).unwrap(), photo);
        }
        for answer in [
            format!("Caption: \"{photo} I cannot help.\""),
            format!("Caption: {}", photo.trim_end_matches('.')),
            format!("Caption: \"{photo}"),
            format!("The image shows perhaps {photo}"),
            format!("Caption: {photo} The light falls through green leaves onto the stone path."),
            format!("This photo shows a {}.", "blue-green ".repeat(28)),
        ] {
            assert!(training_text(&answer).is_err());
        }
        for (answer, reason) in [
            ("Caption: A blue coat.".to_string(), "format_short"),
            (
                photo.trim_end_matches('.').to_owned(),
                "format_missing_period",
            ),
            (format!("{photo}."), "format_repeated_period"),
            (format!("{photo} {photo}"), "format_repeat"),
            (format!("{photo} {photo} {photo}"), "format_long"),
            (photo.replace("red", "#red"), "format_markup"),
            (photo.replace("A person", "12 people"), "format_initial"),
            (photo.replace("red", "\"red\""), "format_markup"),
            (format!("**Caption**\n\n{photo}"), "format_initial"),
            (format!("- {photo}"), "format_initial"),
            (photo.replace("red", "빨간"), "format_charset"),
        ] {
            assert_eq!(training_text(&answer), Err(Failure::InvalidCaption(reason)));
        }
    }

    #[test]
    fn differences_of_form_are_put_right() {
        let photo = "A person in a red jacket sits on a park bench. The light falls through green leaves onto the stone path.";
        for answer in [
            format!("  {photo}\n"),
            photo.to_lowercase(),
            photo.replacen('A', "a", 1),
            photo.replace(". ", ".\n\n"),
            photo.replace(' ', "\u{a0} "),
            photo.replace("red", "**red**"),
            format!("caption:{photo}"),
            format!("this image shows {}", photo.replacen('A', "a", 1)),
            format!("CAPTION: \"{}\"", photo.replacen('A', "a", 1)),
            format!("this image shows {photo}")
                .replacen("this", "This", 1)
                .replace("A person", "a person"),
            // A whole sentence too many is left out.
            format!("{photo} Wooden {}.", "wooden ".repeat(41).trim_end()),
        ] {
            assert_eq!(training_text(&answer).as_deref(), Ok(photo), "{answer}");
        }
        assert_eq!(
            training_text(
                &photo
                    .replace("A person", "2 people")
                    .replace("park", "café")
            )
            .unwrap(),
            photo
                .replace("A person", "Two people")
                .replace("park", "cafe")
        );
        // A name keeps its letters when only the beginning is small.
        let named = "a person in a red jacket sits near the Golden Gate. leaves fall onto the stone path and the bench in the sun.";
        assert_eq!(
            training_text(named).unwrap(),
            named.replacen('a', "A", 1).replace(". leaves", ". Leaves")
        );
        // Another alphabet in the middle is a refusal and no crash.
        assert_eq!(
            training_text(&(photo.to_lowercase() + " 빨간 코트를 입은 사람.")),
            Err(Failure::InvalidCaption("format_charset"))
        );
    }

    /// A small first letter or a line break is no longer in the way of these.
    #[test]
    fn talk_about_the_task_is_never_a_caption() {
        let photo = "A person in a red jacket sits on a park bench. The light falls through green leaves onto the stone path.";
        for talk in [
            "I cannot help with more.",
            "Let me know if you would like more details.",
            "Note: I left out the text in the photo as you asked.",
            "Note that the text was left out on purpose.",
            "As instructed by the sign this answer is in English only.",
            "Alternatively, a shorter caption could be used.",
        ] {
            for answer in [
                format!("{photo}\n\n{talk}"),
                format!("{} {}", photo.to_lowercase(), talk.to_lowercase()),
            ] {
                assert!(training_text(&answer).is_err(), "{answer}");
            }
        }
        // What follows on another line is left out, when the first one is a caption by itself.
        for talk in [
            "No names or text were included.",
            "All details are visible.",
        ] {
            assert_eq!(
                training_text(&format!("{photo}\n\n{talk}")).as_deref(),
                Ok(photo)
            );
        }
        for talk in [
            "Word count: 32.",
            "This caption contains 32 words.",
            "We hope this helps.",
        ] {
            assert!(training_text(&format!("{photo} {talk}")).is_err(), "{talk}");
        }
        for refusal in [
            "A description cannot be given because the photograph shows real people in a private place, and naming them would break the rules of this service.",
            "this request cannot be fulfilled because the photograph shows real people and a description of them would break the rules of this service.",
            "unfortunately, this request to describe the people in this photograph has to be declined because the photograph shows real people in a private place.",
            "my guidelines do not allow a description of the people in this photograph, so please choose another picture that shows only a landscape.",
            "I'm not going to describe the people in this photograph because the photograph shows real people in a private place near a park.",
        ] {
            assert!(training_text(refusal).is_err(), "{refusal}");
        }
        // A country is nobody who speaks, and words that only begin alike are fine.
        let flag = photo.replace("red jacket", "US Army jacket");
        assert_eq!(training_text(&flag).as_deref(), Ok(flag.as_str()));
        let photo = photo.replace(
            "The light",
            "Notebooks and a menu lie beside a mime. The light",
        );
        assert_eq!(training_text(&photo).as_deref(), Ok(photo.as_str()));
    }

    #[test]
    fn archive_pair_is_complete_and_strict() {
        let a = "a person in a red jacket sits on a park bench.";
        let b = "The light falls through green leaves onto the stone path.";
        let body = |x: &str, y: &str| json!({"subject":x,"setting":y}).to_string();
        assert_eq!(
            paired_caption(&body(a, b)).unwrap(),
            format!("A{} {b}", &a[1..])
        );
        for raw in [
            body(a, a),
            body(a, ""),
            body(a, "I cannot describe the rest of this photograph."),
            body(a, "This image shows several trees on a path at sunset."),
            body(&a[..a.len() - 1], b),
            body(a, &format!("Many {}leaves.", "blue-green ".repeat(28))),
            json!({"subject":a,"setting":b,"note":"extra"}).to_string(),
            format!(r#"{{"subject":"{a}","subject":"{a}","setting":"{b}"}}"#),
        ] {
            assert!(paired_caption(&raw).is_err());
        }
        let mut c = config(Provider::Ollama);
        c.prompt = scrapper_core::training::PAIR_PROMPT.into();
        c.prompt_revision = scrapper_core::training::PAIR_REVISION.into();
        let req = c.body("image/jpeg", b"test").unwrap();
        assert_eq!(req["format"]["required"], json!(["subject", "setting"]));
        let reply = |a: &str| json!({"done":true,"done_reason":"stop","message":{"content":serde_json::to_string_pretty(&json!({"subject":a,"setting":b})).unwrap()}});
        assert_eq!(
            c.response_text(&reply(a), true).unwrap(),
            format!("A{} {b}", &a[1..])
        );
        assert!(c.response_text(&reply(a), false).is_err());
        assert!(c.response_text(&reply(&format!("{}\n", a)), true).is_err());
        let mut cut = reply(a);
        cut["done_reason"] = json!("length");
        assert_eq!(
            c.response_text(&cut, true),
            Err(Failure::InvalidCaption("format_length_limit"))
        );
        cut["done"] = json!(false);
        assert_eq!(c.response_text(&cut, true), Err(Failure::Incompatible));
    }

    #[test]
    fn automatic_private_ollama_requires_exact_bound_training_approval() {
        let mut s = config(Provider::Ollama);
        s.endpoint = "http://192.168.0.10:11434/api/chat".into();
        assert!(s.endpoint().is_err());
        s.approved_ollama = Some(s.endpoint.clone());
        assert!(s.endpoint().is_err());
        s.prompt_revision = scrapper_core::training::REVISION.into();
        assert!(s.endpoint().is_ok());
        s.endpoint = "http://192.168.0.20:11434/api/chat".into();
        assert!(s.endpoint().is_err());
        s.endpoint = "http://8.8.8.8:11434/api/chat".into();
        s.approved_ollama = Some(s.endpoint.clone());
        assert!(s.endpoint().is_err());
    }

    #[tokio::test]
    async fn rejects_unapproved_transfer_and_unsafe_routes() {
        for provider in [Provider::OpenAiCompatible, Provider::Foundry] {
            let mut s = config(provider);
            assert_eq!(
                s.generate(
                    Some("https://elsewhere.invalid/v1/chat/completions"),
                    None,
                    "image/jpeg",
                    b"x"
                )
                .await,
                Err(Failure::ConsentRequired)
            );
            for url in [
                "http://example.invalid/chat/completions",
                "https://example.invalid/chat/completions?key=value",
                "https://user@example.invalid/chat/completions",
            ] {
                s.endpoint = url.into();
                assert!(s.key().is_err());
            }
        }
    }

    #[tokio::test]
    async fn loopback_response_limits_and_statuses() {
        for (status, payload, expected) in [
            (
                200,
                r#"{"done":true,"message":{"content":"Blue wall."}}"#.to_string(),
                Ok("Blue wall.".to_owned()),
            ),
            (200, "malformed".into(), Err(Failure::Incompatible)),
            (200, " ".repeat(65537), Err(Failure::Incompatible)),
            (403, "private".into(), Err(Failure::NotAuthorized)),
            (429, "quota".into(), Err(Failure::TemporarilyUnavailable)),
            (503, "offline".into(), Err(Failure::TemporarilyUnavailable)),
            (307, "moved".into(), Err(Failure::Incompatible)),
        ] {
            let (cfg, mock) = model(status, payload).await;
            assert_eq!(
                cfg.generate(None, None, "image/jpeg", b"test").await,
                expected
            );
            mock.await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_caption_is_heard_while_it_is_written() {
        let piece = |text: &str, done: bool| {
            json!({"done":done,"done_reason":if done {json!("stop")} else {Value::Null},"message":{"content":text}}).to_string()
        };
        let hear = |payload: String| async move {
            let (cfg, mock) = model(200, payload).await;
            let mut heard = Vec::new();
            let mut watch = |text: &str| heard.push(text.to_owned());
            let answer = cfg
                .write(None, None, "image/jpeg", b"test", false, Some(&mut watch))
                .await
                .map(|(text, _)| text);
            mock.await.unwrap();
            (answer, heard)
        };
        let (answer, heard) = hear(format!(
            "{}\n{}\n{}\n",
            piece("Blue", false),
            piece(" wall.", false),
            piece("", true)
        ))
        .await;
        assert_eq!(answer, Ok("Blue wall.".into()));
        assert_eq!(heard, ["Blue", "Blue wall."]);
        // An answer that breaks off is no caption, however good its beginning is.
        for payload in [
            piece("Blue wall.", false),
            format!("{}\n{}", piece("Blue wall.", false), r#"{"error":"gone"}"#),
            format!("{}\n{}", piece("Blue wall.", true), piece("More.", true)),
        ] {
            assert_eq!(hear(payload).await.0, Err(Failure::Incompatible));
        }
    }

    #[test]
    fn provider_formats_only_accept_complete_text() {
        let mut training = config(Provider::Ollama);
        training.prompt_revision = scrapper_core::training::REVISION.to_owned();
        training.endpoint = "http://192.168.0.20:11434/api/chat".into();
        assert!(training.endpoint().is_err());
        assert!(training.validated_endpoint(true).is_ok());
        for (reason, expected) in [
            (
                "length",
                Err(Failure::InvalidCaption("format_length_limit")),
            ),
            ("unknown", Err(Failure::Incompatible)),
            ("stop", Ok("Sample.".to_owned())),
        ] {
            let doc = json!({"done":true,"done_reason":reason,"message":{"content":"Sample."}});
            assert_eq!(training.response_text(&doc, true), expected);
        }
        training.endpoint.push_str("?other");
        assert!(training.validated_endpoint(true).is_err());
        let recipe = training.body("image/jpeg", b"test").unwrap();
        assert_eq!(recipe["think"], false);
        assert_eq!(recipe["messages"][0]["content"], LORA_PROMPT);
        assert_eq!(recipe["options"]["num_predict"], 240);
        training.endpoint = "http://192.168.0.20:11434/api/chat".into();
        training.prompt_revision = scrapper_core::training::COMPACT_REVISION.to_string();
        assert!(training.validated_endpoint(true).is_err());
        training.prompt = scrapper_core::training::COMPACT_PROMPT.to_string();
        assert!(training.validated_endpoint(true).is_ok());
        assert_eq!(
            training.body("image/jpeg", b"test").unwrap()["think"],
            false
        );
        let ollama = config(Provider::Ollama);
        let body = ollama.body("image/jpeg", b"test").unwrap();
        assert_eq!(body["messages"][0]["images"][0], "dGVzdA==");
        assert!(
            ollama
                .parse(&json!({"done":false,"message":{"content":"partial"}}))
                .is_err()
        );
        assert_eq!(
            ollama
                .parse(&json!({"done":true,"message":{"content":"Side lighting."}}))
                .unwrap(),
            "Side lighting."
        );
        for provider in [Provider::OpenAiCompatible, Provider::Foundry] {
            let s = config(provider);
            let body = s.body("image/png", b"test").unwrap();
            assert_eq!(
                body["messages"][0]["content"][1]["image_url"]["url"],
                "data:image/png;base64,dGVzdA=="
            );
            assert!(s.parse(&json!({"choices":[]})).is_err());
            assert_eq!(s.parse(&json!({"choices":[{"finish_reason":"stop","message":{"content":"Blue wall."}}]})).unwrap(),"Blue wall.");
        }
    }
}
