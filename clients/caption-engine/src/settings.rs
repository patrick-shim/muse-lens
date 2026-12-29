//! One caption destination and the exact request sent to it.
mod answers;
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

use answers::*;

pub const LORA_PROMPT: &str = muselens_core::captions::training::PROMPT;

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

/// Of settings from before each computer had its address in them.
pub const ARCHIVE_LOCAL: &str = muselens_core::computers::app_settings::OWN_OLLAMA;
impl Settings {
    pub fn training_recipe(&self) -> bool {
        use muselens_core::captions::training::{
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
                if self.prompt_revision == muselens_core::captions::training::PAIR_REVISION {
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
        use muselens_core::captions::training::{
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
mod tests;
