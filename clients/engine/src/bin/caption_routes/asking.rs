//! One computer or service that writes: whether it answers, and what it writes about a photo.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};

impl Config {
    pub fn wire(&self) -> &str {
        self.provider.as_deref().unwrap_or("ollama")
    }
    pub fn token(&self) -> Result<Option<String>> {
        if self.keyed {
            return Ok(Some(former::caption_key(&self.account())?));
        }
        if matches!(self.wire(), "openai" | "claude" | "foundry") {
            return Err("missing key".into());
        }
        Ok(None)
    }
    pub fn auth(
        &self,
        req: reqwest::RequestBuilder,
        key: Option<&str>,
    ) -> Result<reqwest::RequestBuilder> {
        Ok(match (self.wire(), key) {
            ("claude", Some(k)) => req
                .header("anthropic-version", "2023-06-01")
                .header("x-api-key", k),
            ("foundry", Some(k)) => req.header("api-key", k),
            (_, Some(k)) => req.bearer_auth(k),
            ("open_ai_compatible", None) => req,
            _ => return Err("missing key".into()),
        })
    }
    pub async fn probe(&self, http: &reqwest::Client, key: Option<&str>) -> Result<()> {
        if self.kind()? == Provider::Ollama {
            return check_model(http, self).await;
        }
        let endpoint = self
            .origin()?
            .strip_suffix(if self.wire() == "claude" {
                "/messages"
            } else {
                "/chat/completions"
            })
            .ok_or("endpoint")?;
        let doc = response(self.auth(http.get(format!("{endpoint}/models")), key)?).await?;
        if !doc["data"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v["id"] == self.model))
        {
            return Err("model not listed".into());
        }
        Ok(())
    }
    pub async fn infer(
        &self,
        key: Option<&str>,
        bytes: &[u8],
        recipe: Recipe,
        watch: Option<Watch<'_>>,
    ) -> std::result::Result<(String, Option<u64>), Failure> {
        if self.wire() != "claude" {
            return Settings::archive_training(
                self.kind().map_err(|_| Failure::InvalidSettings)?,
                self.origin().map_err(|_| Failure::InvalidSettings)?,
                &self.model,
                key,
                bytes,
                recipe,
                watch,
            )
            .await;
        }
        let mime = muselens_caption_engine::image_mime(bytes).ok_or(Failure::Incompatible)?;
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(300))
            .build()
            .map_err(|_| Failure::InvalidSettings)?;
        let req = self
            .auth(
                http.post(self.origin().map_err(|_| Failure::InvalidSettings)?),
                key,
            )
            .map_err(|_| Failure::NotAuthorized)?;
        let sent=req.header("Content-Type","application/json").body(json!({"model":self.model,"max_tokens":240,"messages":[{"role":"user","content":[{"type":"image","source":{"type":"base64","media_type":mime,"data":STANDARD.encode(bytes)}},{"type":"text","text":muselens_core::captions::training::PROMPT}]}]}).to_string()).send().await;
        let answer = match sent {
            Ok(answer) if matches!(answer.status().as_u16(), 401 | 403 | 429) => {
                return Err(Failure::NotSent);
            }
            Err(error) if error.is_connect() => return Err(Failure::NotSent),
            sent => sent.map_err(|_| Failure::TemporarilyUnavailable)?,
        };
        let doc = read(answer)
            .await
            .map_err(|_| Failure::TemporarilyUnavailable)?;
        if doc["stop_reason"] != "end_turn"
            || doc["content"][0]["type"] != "text"
            || !doc["content"][1].is_null()
        {
            return Err(Failure::Incompatible);
        }
        let body = doc["content"][0]["text"]
            .as_str()
            .ok_or(Failure::Incompatible)?;
        Ok((muselens_caption_engine::training_text(body)?, None))
    }
}
