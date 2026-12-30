//! Reading from the server what is not one of its documents.
use super::*;

impl ApiClient {
    /// One request with the key of this computer, answered as the server said it. A body
    /// that is no JSON object, as from a proxy, is null. The version is asked without the key.
    pub(crate) async fn relay(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Value)> {
        const LARGEST: usize = 1_048_576;
        let (status, _, bytes) = self.plain(method, path, body, LARGEST).await?;
        let body = strict_json::parse(&bytes, LARGEST)
            .ok()
            .filter(Value::is_object);
        Ok((status, body.unwrap_or(Value::Null)))
    }
    /// A photo of the archive as the server hands it out, whole and unchanged on the way.
    pub(crate) async fn photo(&self, path: &str) -> Result<(u16, Vec<u8>)> {
        use sha2::{Digest, Sha256};
        let largest = muselens_core::photos::media::MAX_IMAGE_BYTES as usize;
        let (status, headers, bytes) = self.plain(Method::GET, path, None, largest).await?;
        let expected = headers.get("X-Content-SHA256");
        if status == 200
            && expected.is_none_or(|expected| {
                expected.as_bytes() != hex::encode(Sha256::digest(&bytes)).as_bytes()
            })
        {
            return Err(Error::new(Kind::Transport));
        }
        Ok((status, bytes))
    }
    async fn plain(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        largest: usize,
    ) -> Result<(u16, header::HeaderMap, Vec<u8>)> {
        let unreachable = |_| Error::new(Kind::Transport);
        let request = self.way.request(method, path).await?;
        let mut request = if path == PROBE {
            request
        } else {
            self.signed(request)?
        }
        .header(header::ACCEPT, "application/json, application/octet-stream")
        .header(header::ACCEPT_ENCODING, "identity")
        .header(header::USER_AGENT, "muselens-native-client/1");
        if let Some(body) = body {
            request = request
                .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
                .body(muselens_core::base::canonical::to_string(body)?);
        }
        let mut response = match request.send().await {
            Ok(response) => response,
            Err(error) => {
                self.way.lost().await;
                return Err(unreachable(error));
            }
        };
        let headers = std::mem::take(response.headers_mut());
        let status = response.status().as_u16();
        let mut bytes = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            bytes.extend_from_slice(&chunk.map_err(unreachable)?);
            if bytes.len() > largest {
                return Err(Error::new(Kind::Transport));
            }
        }
        Ok((status, headers, bytes))
    }
    /// Append the rest of a file of `size` bytes, of which `have` are here already.
    pub(crate) async fn download(
        &self,
        path: &str,
        have: u64,
        size: u64,
        output: &mut (impl std::io::Write + Send),
    ) -> Result<()> {
        // The whole file may take long. What must not happen is silence.
        const SILENCE: Duration = Duration::from_secs(60);
        const WHOLE: Duration = Duration::from_secs(6 * 3600);
        let lost = |_| Error::new(Kind::Transport).at_stage(ApiStage::Transport);
        validate_path(path)?;
        let mut request = self
            .signed(self.way.request(Method::GET, path).await?)?
            .timeout(WHOLE)
            .header(header::ACCEPT_ENCODING, "identity")
            .header(header::USER_AGENT, "muselens-native-client/1");
        if have > 0 {
            request = request.header(header::RANGE, format!("bytes={have}-"));
        }
        let response = tokio::time::timeout(SILENCE, request.send())
            .await
            .map_err(|_| Error::new(Kind::Transport))?
            .map_err(lost)?;
        let status = response.status().as_u16();
        let range = response.headers().get(header::CONTENT_RANGE);
        let wanted = format!("bytes {have}-{}/{size}", size - 1);
        if status >= 400 {
            decode_response(response, false).await?;
            return Err(Error::new(Kind::Protocol));
        }
        // Only the part that was asked for fits behind what is here.
        if status != if have > 0 { 206 } else { 200 }
            || have > 0 && range.is_none_or(|range| range.as_bytes() != wanted.as_bytes())
        {
            return Err(Error::new(Kind::Protocol));
        }
        let mut left = size - have;
        let mut stream = response.bytes_stream();
        while left > 0 {
            let part = tokio::time::timeout(SILENCE, stream.next())
                .await
                .map_err(|_| Error::new(Kind::Transport))?
                .ok_or_else(|| Error::new(Kind::Transport))?
                .map_err(lost)?;
            left = left
                .checked_sub(part.len() as u64)
                .ok_or_else(|| Error::new(Kind::Protocol))?;
            output
                .write_all(&part)
                .map_err(crate::base::error::filesystem)?;
        }
        Ok(())
    }
}
