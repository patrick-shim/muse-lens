//! Caption work is independent from the download journal and archive receipts.
//! A local queue entry never grants access to an image or a remote endpoint.
use crate::{
    api::ApiClient,
    lease::Cancellation,
    platform::{Current, Decoder, Directory, ImageDecoder, Platform, PrivateDirectory},
    power::Awake,
    wake,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use scrapper_core::archive_path::ArchivePath;
use scrapper_core::{
    contracts::{
        Validate,
        media::{
            CaptionClaimRequest, CaptionClaimResponse, CaptionCompleteRequest,
            CaptionCompleteResponse,
        },
    },
    media::{AssetReceiptSnapshot, ReceiptState},
};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{path::Path, time::Duration};
use uuid::Uuid;

type Result<T> = std::result::Result<T, Failure>;
pub use scrapper_caption_engine::{
    ARCHIVE_LOCAL, Failure, LORA_PROMPT, Provider, Recipe, Settings, Watch, image_mime, ladder,
    training_text,
};

pub struct Store(Connection);
impl Store {
    pub fn open(private_root: &Path) -> Result<Self> {
        let dir = Directory::open(private_root, false).map_err(|_| Failure::Storage)?;
        dir.private().map_err(|_| Failure::Storage)?;
        let name = "captions.sqlite3";
        drop(
            dir.open_file(name.as_ref(), true, true)
                .map_err(|_| Failure::Storage)?,
        );
        let mut db = Connection::open_with_flags(
            private_root.join(name),
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        dir.verify().map_err(|_| Failure::Storage)?;
        db.busy_timeout(Duration::from_secs(2))?;
        db.execute_batch(
            "PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;",
        )?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id: i64 = tx.query_row("PRAGMA application_id", [], |r| r.get(0))?;
        let rev: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        match (id, rev) {
            (0, 0)
                if !tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema)", [], |r| {
                    r.get::<_, bool>(0)
                })? =>
            {
                tx.execute_batch("CREATE TABLE settings(server TEXT PRIMARY KEY, profile TEXT NOT NULL, revision TEXT NOT NULL) STRICT;
                   CREATE TABLE roots(server TEXT NOT NULL, archive TEXT NOT NULL, root TEXT NOT NULL, PRIMARY KEY(server,archive)) STRICT;
                   CREATE TABLE caption_work(server TEXT NOT NULL,file_id INTEGER NOT NULL CHECK(file_id>0),
                     revision TEXT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, due INTEGER NOT NULL DEFAULT 0,
                     complete INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(server,file_id,revision)) STRICT;
                   PRAGMA application_id=1396920400; PRAGMA user_version=1;")?;
            }
            (1396920400, 1 | 2) => (),
            _ => return Err(Failure::Storage),
        }
        if rev <= 1 {
            tx.execute_batch("ALTER TABLE caption_work ADD COLUMN generation INTEGER NOT NULL DEFAULT 0;
              ALTER TABLE caption_work ADD COLUMN pending TEXT;
              ALTER TABLE caption_work ADD COLUMN digest TEXT;
              CREATE UNIQUE INDEX completion_identity ON caption_work(server,pending) WHERE pending IS NOT NULL;
              PRAGMA user_version=2;")?;
        }
        tx.commit()?;
        Ok(Self(db))
    }
    pub fn configure(&self, server: Uuid, settings: &Settings) -> Result<()> {
        if server.is_nil() {
            return Err(Failure::InvalidSettings);
        }
        let revision = settings.key()?;
        let doc = serde_json::to_string(settings).map_err(|_| Failure::InvalidSettings)?;
        self.0.execute("INSERT INTO settings VALUES(?1,?2,?3) ON CONFLICT(server) DO UPDATE SET profile=excluded.profile,revision=excluded.revision",params![server.to_string(),doc,revision])?;
        Ok(())
    }
    pub fn settings(&self, server: Uuid) -> Result<Option<Settings>> {
        let row = self
            .0
            .query_row(
                "SELECT profile,revision FROM settings WHERE server=?1",
                [server.to_string()],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?;
        row.map(|(doc, revision)| {
            let settings: Settings = serde_json::from_str(&doc).map_err(|_| Failure::Storage)?;
            if settings.key()? != revision {
                return Err(Failure::Storage);
            }
            Ok(settings)
        })
        .transpose()
    }
    pub fn map_root(&self, server: Uuid, archive: Uuid, root: &str) -> Result<()> {
        if server.is_nil() {
            return Err(Failure::InvalidSettings);
        }
        ArchivePath::stored(archive, "file")
            .and_then(|p| p.resolve(archive, Current::ARCHIVE, root))
            .map_err(|_| Failure::InvalidSettings)?;
        self.0.execute("INSERT INTO roots VALUES(?1,?2,?3) ON CONFLICT(server,archive) DO UPDATE SET root=excluded.root",params![server.to_string(),archive.to_string(),root])?;
        Ok(())
    }
    pub fn resolve(&self, server: Uuid, archive: Uuid, path: &ArchivePath) -> Result<String> {
        let root: String = self.0.query_row(
            "SELECT root FROM roots WHERE server=?1 AND archive=?2",
            params![server.to_string(), archive.to_string()],
            |r| r.get(0),
        )?;
        path.resolve(archive, Current::ARCHIVE, &root)
            .map_err(|_| Failure::InvalidSettings)
    }
    pub fn enqueue(&self, server: Uuid, file: i64) -> Result<bool> {
        let cfg = self.settings(server)?.ok_or(Failure::InvalidSettings)?;
        Ok(self.0.execute("INSERT INTO caption_work(server,file_id,revision) VALUES(?1,?2,?3) ON CONFLICT DO NOTHING",params![server.to_string(),file,cfg.key()?])?==1)
    }
    /// Allow a full server lease plus transport time. Count model calls separately.
    pub fn next(&self, server: Uuid, now: i64) -> Result<Option<Attempt>> {
        self.reserve(server, now, None)
    }
    fn reserve(&self, server: Uuid, now: i64, version: Option<i64>) -> Result<Option<Attempt>> {
        let s = self.settings(server)?.ok_or(Failure::InvalidSettings)?;
        let revision = s.key()?;
        let due = now.checked_add(420).ok_or(Failure::Storage)?;
        Ok(self
            .0
            .query_row(
                "UPDATE caption_work SET generation=generation+1,due=?4
             WHERE rowid=(SELECT w.rowid FROM caption_work w JOIN settings s USING(server,revision)
               WHERE w.server=?1 AND w.revision=?2 AND w.complete=0 AND w.pending IS NULL AND w.generation<12 AND w.attempts<?3 AND w.due<=?5 AND (?6 IS NULL OR w.file_id=?6)
               ORDER BY w.due,w.file_id LIMIT 1) RETURNING file_id,generation",
                params![server.to_string(), revision, s.max_attempts, due, now, version],
                |r| {
                    Ok(Attempt {
                        server,
                        revision: revision.clone(),
                        file: r.get(0)?,
                        number: r.get(1)?,
                    })
                },
            )
            .optional()?)
    }
    fn tries(&self, item: &Attempt) -> Result<i64> {
        Ok(self.0.query_row(
            "SELECT attempts FROM caption_work WHERE server=?1 AND file_id=?2 AND revision=?3",
            params![item.server.to_string(), item.file, item.revision],
            |row| row.get(0),
        )?)
    }
    /// The computer slept during this attempt. Learn whether its caption arrived, and
    /// otherwise put the photo back as it was before.
    async fn settle_after_sleep(
        &self,
        api: &ApiClient,
        item: &Attempt,
        tries: i64,
        awake: &Awake,
        cancel: &Cancellation,
    ) -> Result<bool> {
        let key = || params_of(item);
        let mut pauses = wake::Pauses::new();
        while self.0.query_row(
            "SELECT pending IS NOT NULL FROM caption_work WHERE server=?1 AND file_id=?2 AND revision=?3",
            key(),
            |row| row.get(0),
        )? {
            match until_stopped(cancel, self.reconcile_pending(api, i64::MAX)).await {
                Err(Failure::TemporarilyUnavailable) => awake
                    .wait(pauses.next(), cancel)
                    .await
                    .map_err(|_| Failure::Cancelled)?,
                settled => drop(settled?),
            }
        }
        awake.work();
        self.0.execute(
            "UPDATE caption_work SET generation=generation-1,attempts=?5,due=0
             WHERE server=?1 AND file_id=?2 AND revision=?3 AND generation=?4 AND complete=0",
            params![
                item.server.to_string(),
                item.file,
                item.revision,
                item.number,
                tries
            ],
        )?;
        Ok(self.0.query_row(
            "SELECT complete FROM caption_work WHERE server=?1 AND file_id=?2 AND revision=?3",
            key(),
            |row| row.get(0),
        )?)
    }
    fn begin_inference(&self, item: &Attempt, limit: u8) -> Result<()> {
        if self.0.execute(
            "UPDATE caption_work SET attempts=attempts+1
          WHERE server=?1 AND file_id=?2 AND revision=?3 AND generation=?4 AND complete=0
          AND pending IS NULL AND attempts<?5",
            params![
                item.server.to_string(),
                item.file,
                item.revision,
                item.number,
                limit
            ],
        )? != 1
        {
            return Err(Failure::Storage);
        }
        Ok(())
    }
    fn pending(&self, item: &Attempt, key: Uuid, result: &CaptionCompleteRequest) -> Result<()> {
        let digest = hex::encode(
            scrapper_core::canonical::request_digest("caption.complete", result)
                .map_err(|_| Failure::Incompatible)?,
        );
        if self.0.execute("UPDATE caption_work SET pending=?5,digest=?6
          WHERE server=?1 AND file_id=?2 AND revision=?3 AND generation=?4 AND complete=0 AND pending IS NULL",
          params![item.server.to_string(),item.file,item.revision,item.number,key.to_string(),digest])?!=1 {return Err(Failure::Storage)}
        Ok(())
    }
    /// Reconcile even when the last inference attempt has already been consumed.
    pub async fn reconcile_pending(&self, api: &ApiClient, now: i64) -> Result<Option<i64>> {
        let agent = api.agent_id.ok_or(Failure::NotAuthorized)?.to_string();
        let Some((id,digest))=self.0.query_row("SELECT pending,digest FROM caption_work WHERE server=?1 AND pending IS NOT NULL AND due<=?2 ORDER BY due,file_id LIMIT 1",params![agent,now],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?))).optional()? else {return Ok(None)};
        let request =
            json!({"operation":"caption.complete","request_id":id,"request_sha256":digest});
        let response: scrapper_core::contracts::agents::IdempotencyReconcileResponse = api
            .read("/api/v1/idempotency/reconcile", Some(&request))
            .await
            .map_err(refused)?;
        if response.request_id.to_string() != id
            || response.operation != "caption.complete"
            || response.request_sha256 != digest
        {
            return Err(Failure::Incompatible);
        }
        let caption = match (
            response.found,
            response.response_status,
            response.response_body,
        ) {
            (true, Some(200), Some(doc)) => Some(
                CaptionCompleteResponse::decode(doc)
                    .map_err(|_| Failure::Incompatible)?
                    .caption_id,
            ),
            (false, None, None) => None,
            _ => return Err(Failure::Incompatible),
        };
        if self.0.execute("UPDATE caption_work SET complete=?4,pending=NULL,digest=NULL WHERE server=?1 AND pending=?2 AND digest=?3",params![agent,id,digest,caption.is_some()])?!=1 {return Err(Failure::Storage)}
        Ok(caption)
    }
    /// Only the matching server acknowledgement can settle an attempt.
    fn acknowledge(&self, item: &Attempt) -> Result<bool> {
        Ok(self.0.execute("UPDATE caption_work SET complete=1,pending=NULL,digest=NULL WHERE server=?1 AND file_id=?2 AND revision=?3 AND generation=?4 AND complete=0",
            params![item.server.to_string(),item.file,item.revision,item.number])?==1)
    }
}
fn params_of(item: &Attempt) -> (String, i64, &str) {
    (item.server.to_string(), item.file, &item.revision)
}
#[derive(Clone)]
pub struct Attempt {
    server: Uuid,
    revision: String,
    file: i64,
    number: u8,
}

pub struct Original<'a> {
    pub receipt: &'a AssetReceiptSnapshot,
    pub mime: &'a str,
    pub bytes: &'a [u8],
}
pub struct Authorization<'a> {
    pub approved_endpoint: Option<&'a str>,
    pub key: Option<&'a str>,
}
/// Only an answer that never came is worth asking for again.
fn refused(error: crate::error::Error) -> Failure {
    match error.kind {
        crate::error::Kind::Transport | crate::error::Kind::Service => {
            Failure::TemporarilyUnavailable
        }
        crate::error::Kind::Authentication => Failure::NotAuthorized,
        _ => Failure::Incompatible,
    }
}
async fn post<P: Validate, R: Validate>(
    api: &ApiClient,
    path: &str,
    payload: &P,
    request: Uuid,
) -> Result<R> {
    payload.validate().map_err(|_| Failure::Incompatible)?;
    let document = serde_json::to_value(payload).map_err(|_| Failure::Incompatible)?;
    let result = api
        .request(
            reqwest::Method::POST,
            path,
            Some(&document),
            Some(request),
            false,
        )
        .await
        .map_err(refused)?
        .ok_or(Failure::Incompatible)?;
    R::decode(result).map_err(|_| Failure::Incompatible)
}
async fn until_stopped<T>(
    cancel: &Cancellation,
    work: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    tokio::select! {biased;
        _=cancel.cancelled()=>Err(Failure::Cancelled),
        result=work=>result,
    }
}
impl Attempt {
    pub fn version_id(&self) -> i64 {
        self.file
    }
    /// The host scopes the private store to this enrolled client. A fresh
    /// verified receipt and matching original are mandatory even on retry.
    pub async fn dispatch(
        self,
        store: &Store,
        api: &ApiClient,
        image: Original<'_>,
        auth: Authorization<'_>,
        cancel: &Cancellation,
    ) -> Result<i64> {
        self.dispatch_measured(store, api, image, auth, cancel, None)
            .await
    }
    async fn dispatch_measured(
        self,
        store: &Store,
        api: &ApiClient,
        image: Original<'_>,
        auth: Authorization<'_>,
        cancel: &Cancellation,
        routing: Option<(&Path, &crate::caption_routing::Target)>,
    ) -> Result<i64> {
        let mut s = store
            .settings(self.server)?
            .ok_or(Failure::InvalidSettings)?;
        if let Some((_, target)) = routing {
            if s.provider != Provider::Ollama
                || s.model != target.model
                || s.endpoint != format!("{}/api/chat", target.origin)
                || !s.training_recipe()
            {
                return Err(Failure::InvalidSettings);
            }
            s.approved_ollama = Some(s.endpoint.clone());
        }
        let r = image.receipt;
        r.validate().map_err(|_| Failure::Incompatible)?;
        if api.agent_id != Some(self.server)
            || s.key()? != self.revision
            || r.state != ReceiptState::Retained
            || r.verified_file_version_id != Some(self.file as u64)
            || image.bytes.len() > 20 * 1024 * 1024
            || !matches!(image.mime, "image/jpeg" | "image/png" | "image/webp")
            || crate::media::hash_bytes(image.bytes).map_err(|_| Failure::Incompatible)?
                != r.byte_identity
        {
            return Err(Failure::Incompatible);
        }
        if !s.endpoint()?.1 && auth.approved_endpoint != Some(s.endpoint.as_str()) {
            return Err(Failure::ConsentRequired);
        }
        let receipt_id = Uuid::parse_str(&r.receipt_id).map_err(|_| Failure::Incompatible)?;
        let payload = CaptionClaimRequest {
            receipt_id,
            version_id: self.file,
            identity: r.byte_identity.clone(),
            model: s.model.clone(),
            provider: serde_json::to_value(s.provider)
                .map_err(|_| Failure::InvalidSettings)?
                .as_str()
                .ok_or(Failure::InvalidSettings)?
                .to_owned(),
            prompt_revision: s.prompt_revision.clone(),
        };
        cancel.check().map_err(|_| Failure::Cancelled)?;
        let start = std::time::Instant::now();
        let grant: CaptionClaimResponse =
            post(api, "/api/v1/captions/claim", &payload, Uuid::new_v4()).await?;
        if let Some(id) = grant.existing_caption_id {
            if grant.attempt.is_some() || grant.replayed {
                return Err(Failure::Incompatible);
            }
            if !store.acknowledge(&self)? {
                return Err(Failure::Storage);
            }
            return Ok(id);
        }
        let attempt = grant
            .attempt
            .filter(|id| !id.is_nil() && !grant.replayed)
            .ok_or(Failure::TemporarilyUnavailable)?;
        if start.elapsed() + Duration::from_secs(u64::from(s.timeout_seconds) + 15)
            >= Duration::from_secs(360)
            || store
                .settings(self.server)?
                .ok_or(Failure::InvalidSettings)?
                .key()?
                != self.revision
        {
            return Err(Failure::TemporarilyUnavailable);
        }
        let (caption, eval_ms) = until_stopped(cancel, async {
            store.begin_inference(&self, s.max_attempts)?;
            if routing.is_some() {
                s.generate_measured(
                    auth.approved_endpoint,
                    auth.key,
                    image.mime,
                    image.bytes,
                    true,
                )
                .await
                .and_then(|(raw, ms)| Ok((training_text(&raw)?, ms)))
            } else {
                s.generate(auth.approved_endpoint, auth.key, image.mime, image.bytes)
                    .await
                    .map(|caption| (caption, None))
            }
        })
        .await?;
        if let (Some((dir, target)), Some(ms)) = (routing, eval_ms) {
            crate::caption_routing::record(dir, target, ms);
        }
        let result = CaptionCompleteRequest {
            receipt_id,
            version_id: self.file,
            attempt,
            caption,
        };
        let key = Uuid::new_v4();
        store.pending(&self, key, &result)?;
        let path = "/api/v1/captions/complete";
        let mut pauses = wake::Pauses::new();
        let mut again = true;
        let ack: CaptionCompleteResponse = loop {
            match post(api, path, &result, key).await {
                // The network comes back a little after the computer.
                Err(Failure::TemporarilyUnavailable) if wake::recent() && pauses.few() => cancel
                    .wait(pauses.next())
                    .await
                    .map_err(|_| Failure::Cancelled)?,
                Err(Failure::TemporarilyUnavailable) if std::mem::take(&mut again) => {}
                response => break response?,
            }
        };
        if !store.acknowledge(&self)? {
            return Err(Failure::Storage);
        }
        Ok(ack.caption_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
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
    #[test]
    fn relaunch_preserves_scope_retries_and_exact_spelling() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap().join("client");
        crate::bootstrap::private_directory(&dir, true).unwrap();
        let server = Uuid::new_v4();
        let archive = Uuid::new_v4();
        let original = ArchivePath::stored(archive, "강-東京/中文-Café.jpg").unwrap();
        let root = if cfg!(windows) {
            r"C:\原本"
        } else {
            "/Volumes/原本"
        };
        let s = Store::open(&dir).unwrap();
        s.configure(server, &config(Provider::Ollama)).unwrap();
        s.map_root(server, archive, root).unwrap();
        assert!(s.enqueue(server, 12).unwrap());
        assert!(!s.enqueue(server, 12).unwrap());
        let expired = s.next(server, 100).unwrap().unwrap();
        s.begin_inference(&expired, 2).unwrap();
        drop(s);
        let s = Store::open(&dir).unwrap();
        assert_eq!(
            s.resolve(server, archive, &original).unwrap(),
            original.resolve(archive, Current::ARCHIVE, root).unwrap()
        );
        assert!(s.resolve(Uuid::new_v4(), archive, &original).is_err());
        assert!(s.next(server, 519).unwrap().is_none());
        let next = s.next(server, 520).unwrap().unwrap();
        s.begin_inference(&next, 2).unwrap();
        assert!(!s.acknowledge(&expired).unwrap());
        assert!(s.next(server, 1000).unwrap().is_none());
        assert!(s.acknowledge(&next).unwrap());
        assert!(!s.enqueue(server, 12).unwrap());
        let mut updated = config(Provider::Ollama);
        updated.prompt_revision = "v2".into();
        s.configure(server, &updated).unwrap();
        assert!(s.enqueue(server, 12).unwrap());
        assert_eq!(s.next(server, 1000).unwrap().unwrap().file, 12);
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
    #[tokio::test]
    async fn restart_reconciles_the_last_attempt_without_an_image() {
        use crate::test_http::{Peer, Reply};
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap().join("client");
        crate::bootstrap::private_directory(&dir, true).unwrap();
        let user = Uuid::new_v4();
        let store = Store::open(&dir).unwrap();
        let mut cfg = config(Provider::Ollama);
        cfg.max_attempts = 1;
        store.configure(user, &cfg).unwrap();
        store.enqueue(user, 12).unwrap();
        let item = store.next(user, 0).unwrap().unwrap();
        store.begin_inference(&item, 1).unwrap();
        let result = CaptionCompleteRequest {
            receipt_id: Uuid::new_v4(),
            version_id: 12,
            attempt: Uuid::new_v4(),
            caption: "Blue wall.".into(),
        };
        let key = Uuid::new_v4();
        store.pending(&item, key, &result).unwrap();
        drop(store);
        let store = Store::open(&dir).unwrap();
        assert!(store.next(user, 999).unwrap().is_none());
        let digest = hex::encode(
            scrapper_core::canonical::request_digest("caption.complete", &result).unwrap(),
        );
        let peer = Peer::start(
            vec![Reply::Json(
                200,
                json!({"operation":"caption.complete","request_id":key,"request_sha256":digest,
            "found":true,"response_body":{"caption_id":42},"response_status":200}),
            )],
            user,
        )
        .await;
        assert_eq!(
            store.reconcile_pending(&peer.client, 999).await,
            Ok(Some(42))
        );
        assert_eq!(store.reconcile_pending(&peer.client, 1000).await, Ok(None));
        let seen = peer.finish().await;
        assert_eq!(seen[0].path, "/api/v1/idempotency/reconcile");
        assert_eq!(
            seen[0].body,
            json!({"operation":"caption.complete","request_id":key,"request_sha256":digest})
        );
        assert!(seen[0].authenticated && seen[0].idempotency.is_none());
    }
    #[tokio::test]
    async fn stop_after_claim_prevents_transfer_and_interrupts_inflight_work() {
        let cancel = Cancellation::default();
        cancel.cancel();
        let result: Result<()> = until_stopped(&cancel, async { panic!("transfer started") }).await;
        assert_eq!(result, Err(Failure::Cancelled));
        let cancel = Cancellation::default();
        let result: Result<()> = until_stopped(&cancel, async {
            cancel.cancel();
            std::future::pending().await
        })
        .await;
        assert_eq!(result, Err(Failure::Cancelled));
    }
    #[tokio::test]
    async fn verified_dispatch_replays_only_the_missing_acknowledgement() {
        use crate::test_http::{Peer, Reply};
        let user = Uuid::new_v4();
        let ticket = Uuid::new_v4();
        let peer = Peer::start(
            vec![
                Reply::Json(
                    200,
                    json!({"attempt":null,"replayed":false,"existing_caption_id":123}),
                ),
                Reply::Json(200, json!({"attempt":ticket,"replayed":true})),
                Reply::Json(200, json!({"attempt":ticket,"replayed":false})),
                Reply::Disconnect,
                Reply::Json(200, json!({"caption_id":42})),
            ],
            user,
        )
        .await;
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap().join("client");
        crate::bootstrap::private_directory(&dir, true).unwrap();
        let store = Store::open(&dir).unwrap();
        let (cfg, mock) = model(
            200,
            json!({"done":true,"message":{"content":"Blue wall."}}).to_string(),
        )
        .await;
        store.configure(user, &cfg).unwrap();
        let state = ReceiptState::Retained;
        let receipt = AssetReceiptSnapshot {
            contract_version: 1,
            receipt_id: Uuid::new_v4().to_string(),
            job_id: Uuid::new_v4().to_string(),
            asset_id: 1,
            state,
            action: state.action(),
            byte_identity: crate::media::hash_bytes(b"test").unwrap(),
            report_id: Some(Uuid::new_v4().to_string()),
            upload_id: None,
            verified_file_version_id: Some(12),
            verification_origin: Some("archive".into()),
            replayed: false,
        };
        let image = |bytes| Original {
            receipt: &receipt,
            mime: "image/jpeg",
            bytes,
        };
        let cancel = Cancellation::default();
        let auth = || Authorization {
            approved_endpoint: None,
            key: None,
        };
        let mut cfg = cfg;
        cfg.max_attempts = 1;
        store.configure(user, &cfg).unwrap();
        assert!(store.enqueue(user, 12).unwrap());
        let pick = |time| store.next(user, time).unwrap().unwrap();
        let mut existing = receipt.clone();
        existing.verified_file_version_id = Some(11);
        store.enqueue(user, 11).unwrap();
        assert_eq!(
            pick(0)
                .dispatch(
                    &store,
                    &peer.client,
                    Original {
                        receipt: &existing,
                        mime: "image/jpeg",
                        bytes: b"test"
                    },
                    auth(),
                    &cancel
                )
                .await,
            Ok(123)
        );
        assert_eq!(
            pick(1)
                .dispatch(&store, &peer.client, image(b"mismatch"), auth(), &cancel)
                .await,
            Err(Failure::Incompatible)
        );
        assert_eq!(
            pick(500)
                .dispatch(&store, &peer.client, image(b"test"), auth(), &cancel)
                .await,
            Err(Failure::TemporarilyUnavailable)
        );
        assert_eq!(
            pick(1000)
                .dispatch(&store, &peer.client, image(b"test"), auth(), &cancel)
                .await,
            Ok(42)
        );
        mock.await.unwrap();
        let seen = peer.finish().await;
        assert!(
            seen.iter()
                .all(|x| x.authenticated && x.idempotency.is_some())
        );
        assert_eq!(seen[0].path, "/api/v1/captions/claim");
        assert_eq!(seen[3].path, "/api/v1/captions/complete");
        assert_eq!(seen[3].body["caption"], "Blue wall.");
        assert_eq!(seen[3].body, seen[4].body);
        assert_eq!(seen[3].idempotency, seen[4].idempotency);
        assert!(!store.enqueue(user, 12).unwrap());
    }
    #[test]
    fn a_photo_kept_by_a_person_check_is_not_checked_again() {
        let receipt = |state: ReceiptState, report: Option<Uuid>| AssetReceiptSnapshot {
            contract_version: 1,
            receipt_id: Uuid::new_v4().to_string(),
            job_id: Uuid::new_v4().to_string(),
            asset_id: 1,
            state,
            action: state.action(),
            byte_identity: crate::media::hash_bytes(b"test").unwrap(),
            report_id: report.map(|id| id.to_string()),
            upload_id: None,
            verified_file_version_id: Some(12),
            verification_origin: Some("archive".into()),
            replayed: false,
        };
        let report = Some(Uuid::new_v4());
        assert!(checked_before(&receipt(ReceiptState::Retained, report)));
        // It was in the archive already, so no app looked at it.
        assert!(!checked_before(&receipt(ReceiptState::Retained, None)));
        assert!(!checked_before(&receipt(ReceiptState::Filtered, report)));
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn batch_continues_after_missing_original_and_reopens_queue() {
        use crate::{
            lease::Cancellation,
            pipe::NativePipe,
            test_http::{Peer, Reply},
        };
        let user = Uuid::new_v4();
        let archive = Uuid::new_v4();
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let dir = root.join("client");
        crate::bootstrap::private_directory(&dir, true).unwrap();
        std::fs::create_dir(root.join("사진")).unwrap();
        let bytes = b"\xff\xd8\xfftest";
        let path = root.join("사진/日本.jpg");
        std::fs::write(&path, bytes).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o400)).unwrap();
        let source = |version, filename: &str| {
            let state = ReceiptState::Retained;
            let receipt = AssetReceiptSnapshot {
                contract_version: 1,
                receipt_id: Uuid::new_v4().to_string(),
                job_id: Uuid::new_v4().to_string(),
                asset_id: version,
                state,
                action: state.action(),
                byte_identity: crate::media::hash_bytes(bytes).unwrap(),
                report_id: Some(Uuid::new_v4().to_string()),
                upload_id: None,
                verified_file_version_id: Some(version),
                verification_origin: Some("archive_file".into()),
                replayed: false,
            };
            json!({"relative_path":filename,"receipt":receipt})
        };
        let missing = source(1, "사진/missing.jpg");
        let peer = Peer::start(
            vec![
                Reply::Json(
                    200,
                    json!({"sources":[missing, source(2, "사진/日本.jpg")]}),
                ),
                Reply::Json(200, json!({"attempt":Uuid::new_v4(),"replayed":false})),
                Reply::Json(200, json!({"caption_id":7})),
                Reply::Json(200, json!({"sources":[missing]})),
            ],
            user,
        )
        .await;
        let (settings, mock) = model(
            200,
            json!({"done":true,"message":{"content":"Blue wall."}}).to_string(),
        )
        .await;
        let batch = Batch {
            automatic: None,
            settings: Some(settings),
            archive,
            root: root.to_str().unwrap().into(),
            approved_endpoint: None,
            key: None,
        };
        let (engine, _reader) = std::os::unix::net::UnixStream::pair().unwrap();
        let pipe = NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into())
            .unwrap();
        let cancel = Cancellation::default();
        let first = batch
            .process(&peer.client, &dir, &pipe, &cancel)
            .await
            .unwrap();
        assert_eq!((first["confirmed"], first["unavailable"]), (1, 1));
        let second = batch
            .process(&peer.client, &dir, &pipe, &cancel)
            .await
            .unwrap();
        assert_eq!(second["waiting"], 1);
        mock.await.unwrap();
        let seen = peer.finish().await;
        assert!(seen.iter().all(|s| s.authenticated));
        assert_eq!(
            seen[0].path,
            format!("/api/v1/captions/sources/{archive}/0")
        );
        assert_eq!(seen[2].body["caption"], "Blue wall.");
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }

    /// After a sleep, too, only an answer that never came is waited for.
    #[tokio::test]
    async fn a_refusal_after_a_sleep_ends_the_wait() {
        use crate::test_http::{Peer, Reply};
        let user = Uuid::new_v4();
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap().join("client");
        crate::bootstrap::private_directory(&dir, true).unwrap();
        let store = Store::open(&dir).unwrap();
        store.configure(user, &config(Provider::Ollama)).unwrap();
        store.enqueue(user, 2).unwrap();
        let item = store.next(user, 0).unwrap().unwrap();
        store
            .0
            .execute(
                "UPDATE caption_work SET pending=?1,digest='digest'",
                [Uuid::new_v4().to_string()],
            )
            .unwrap();
        wake::testing::sleep(Duration::from_secs(600));
        let (awake, cancel) = (Awake::working(), Cancellation::default());
        for (status, code, failure) in [
            (401, "invalid_agent_credential", Failure::NotAuthorized),
            (400, "invalid_request", Failure::Incompatible),
        ] {
            let body = json!({"code":code,"message":"Fixture refusal."});
            let peer = Peer::answering(user, move |_| Reply::Json(status, body.clone())).await;
            let settled = store.settle_after_sleep(&peer.client, &item, 0, &awake, &cancel);
            let settled = tokio::time::timeout(Duration::from_secs(5), settled).await;
            assert_eq!(settled.unwrap(), Err(failure), "{status}");
        }
    }
    /// The photo waits for its caption while the computer sleeps. In the first round the
    /// model loses its connection, in the second the caption is stored but the answer of
    /// the server gets lost.
    #[cfg(unix)]
    #[test]
    fn a_sleep_during_a_caption_uses_no_attempt_and_stores_it_once() {
        use crate::{
            pipe::NativePipe,
            test_http::{Peer, Reply},
        };
        use std::{
            os::unix::fs::PermissionsExt,
            sync::{Arc, Mutex},
        };
        #[derive(Default)]
        struct Server {
            held: Option<(Uuid, chrono::DateTime<chrono::Utc>)>,
            stored: Vec<String>,
            settled: Option<String>,
            lost: bool,
            asked: u32,
            slept: bool,
        }
        async fn round(jump: u64, lease: i64, while_storing: bool) {
            let name = format!("{jump} s, lease of {lease} s, storing: {while_storing}");
            let jump = Duration::from_secs(jump);
            let user = Uuid::new_v4();
            let archive = Uuid::new_v4();
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().canonicalize().unwrap();
            let dir = root.join("client");
            crate::bootstrap::private_directory(&dir, true).unwrap();
            let bytes = b"\xff\xd8\xfftest";
            let path = root.join("photo.jpg");
            std::fs::write(&path, bytes).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o400)).unwrap();
            let state = ReceiptState::Retained;
            let page = json!({"sources":[{"relative_path":"photo.jpg","receipt":AssetReceiptSnapshot {
                contract_version: 1,
                receipt_id: Uuid::new_v4().to_string(),
                job_id: Uuid::new_v4().to_string(),
                asset_id: 2,
                state,
                action: state.action(),
                byte_identity: crate::media::hash_bytes(bytes).unwrap(),
                report_id: Some(Uuid::new_v4().to_string()),
                upload_id: None,
                verified_file_version_id: Some(2),
                verification_origin: Some("archive_file".into()),
                replayed: false,
            }}]});
            let server = Arc::new(Mutex::new(Server::default()));
            let shared = server.clone();
            let peer = Peer::answering(user, move |request| {
                let mut server = shared.lock().unwrap();
                if std::mem::take(&mut server.lost) {
                    return Reply::Disconnect;
                }
                Reply::Json(
                    200,
                    match request.path.rsplit('/').next().unwrap() {
                        "claim" => {
                            let free = server.held.is_none_or(|(_, end)| end <= wake::now());
                            if free {
                                let end = wake::now() + chrono::Duration::seconds(lease);
                                server.held = Some((Uuid::new_v4(), end));
                            }
                            json!({"attempt":free.then(|| server.held.unwrap().0),"replayed":false})
                        }
                        "complete" => {
                            let (attempt, end) = server.held.unwrap();
                            assert_eq!(request.body["attempt"], json!(attempt));
                            if server.settled != request.idempotency {
                                assert!(end > wake::now());
                                server.stored.push(request.body["caption"].to_string());
                                server.settled = request.idempotency.clone();
                            }
                            if while_storing && !server.slept {
                                server.slept = true;
                                wake::testing::sleep(jump);
                                return Reply::Disconnect;
                            }
                            json!({"caption_id":42})
                        }
                        "reconcile" => {
                            let found =
                                request.body["request_id"].as_str() == server.settled.as_deref();
                            json!({"operation":"caption.complete",
                                "request_id":request.body["request_id"],
                                "request_sha256":request.body["request_sha256"],"found":found,
                                "response_body":found.then(|| json!({"caption_id":42})),
                                "response_status":found.then_some(200)})
                        }
                        _ => page.clone(),
                    },
                )
            })
            .await;
            let shared = server.clone();
            let model = Peer::answering(user, move |_| {
                let mut server = shared.lock().unwrap();
                server.asked += 1;
                if !while_storing && !server.slept {
                    server.slept = true;
                    server.lost = true;
                    wake::testing::sleep(jump);
                    return Reply::Disconnect;
                }
                Reply::Json(200, json!({"done":true,"message":{"content":"Blue wall."}}))
            })
            .await;
            let mut settings = config(Provider::Ollama);
            settings.max_attempts = 1;
            settings.endpoint = model.client.url("/api/chat");
            let batch = Batch {
                automatic: None,
                settings: Some(settings),
                archive,
                root: root.to_str().unwrap().into(),
                approved_endpoint: None,
                key: None,
            };
            let (engine, _reader) = std::os::unix::net::UnixStream::pair().unwrap();
            let pipe =
                NativePipe::from_descriptors(engine.try_clone().unwrap().into(), engine.into())
                    .unwrap();
            let counts = batch
                .process(&peer.client, &dir, &pipe, &Cancellation::default())
                .await
                .unwrap();
            assert_eq!((counts["confirmed"], counts["waiting"]), (1, 0), "{name}");
            let server = server.lock().unwrap();
            assert!(server.slept, "{name}");
            assert_eq!(server.stored.len(), 1, "{name}");
            // Nothing is written twice when only the answer was lost.
            assert_eq!(server.asked, if while_storing { 1 } else { 2 }, "{name}");
            let tries: i64 = Store::open(&dir)
                .unwrap()
                .0
                .query_row("SELECT attempts FROM caption_work", [], |row| row.get(0))
                .unwrap();
            assert_eq!(tries, 1, "{name}");
        }
        let rounds = [(60, 30), (600, 360), (36_000, 360), (60, 64)]
            .into_iter()
            .flat_map(|(jump, lease)| [(jump, lease, true), (jump, lease, false)])
            .map(|(jump, lease, storing)| {
                // Each on a computer of its own, because each has its own clock.
                std::thread::spawn(move || {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .unwrap()
                        .block_on(round(jump, lease, storing));
                })
            })
            .collect::<Vec<_>>();
        for round in rounds {
            round.join().unwrap();
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    settings: Option<Settings>,
    archive: Uuid,
    root: String,
    approved_endpoint: Option<String>,
    key: Option<String>,
    #[serde(default)]
    automatic: Option<AutomaticRouting>,
}
mod batch;
use batch::{AutomaticRouting, BatchRoutes};

/// How long the server keeps a photo for one caption, and a little more.
const SERVER_LEASE: Duration = Duration::from_secs(7 * 60);

impl Batch {
    pub async fn run(
        self,
        path: &Path,
        pipe: &crate::pipe::NativePipe,
        cancel: &Cancellation,
    ) -> crate::error::Result<std::collections::BTreeMap<String, u64>> {
        let b = crate::bootstrap::load(path)?;
        let api = ApiClient::enrolled(&b)?;
        let private_root = crate::runtime::state_paths(&b)?;
        self.process(&api, private_root, pipe, cancel).await
    }

    async fn process(
        &self,
        api: &ApiClient,
        private_root: &Path,
        pipe: &crate::pipe::NativePipe,
        cancel: &Cancellation,
    ) -> crate::error::Result<std::collections::BTreeMap<String, u64>> {
        use crate::error::{Error, Kind};
        let awake = Awake::working();
        let agent = api.agent_id.ok_or_else(|| Error::new(Kind::Bootstrap))?;
        let invalid = |_| Error::new(Kind::Bootstrap);
        let mut routes = BatchRoutes::new(self).map_err(invalid)?;
        let revision = routes.cursor().map_err(invalid)?;

        Directory::open_archive(Path::new(&self.root))?;
        let store = Store::open(private_root).map_err(invalid)?;
        store
            .map_root(agent, self.archive, &self.root)
            .map_err(invalid)?;
        if let Some(settings) = &self.settings {
            store.configure(agent, settings).map_err(invalid)?;
        }
        let cursor = format!("{agent}/{}/{revision}", self.archive);
        let db = &store.0;
        let storage = |_| Error::new(Kind::Bootstrap);
        db.execute_batch("CREATE TABLE IF NOT EXISTS caption_scan(scope TEXT PRIMARY KEY, version INTEGER NOT NULL CHECK(version>=0)) STRICT;").map_err(storage)?;
        let mut after: i64 = db
            .query_row(
                "SELECT version FROM caption_scan WHERE scope=?1",
                [&cursor],
                |row| row.get(0),
            )
            .optional()
            .map_err(storage)?
            .unwrap_or(0);
        let now = || chrono::Utc::now().timestamp();
        let mut pauses = wake::Pauses::new();
        loop {
            match store.reconcile_pending(api, now()).await {
                Err(Failure::TemporarilyUnavailable) if wake::recent() => {
                    awake.wait(pauses.next(), cancel).await?;
                }
                Err(_) => return Err(Error::new(Kind::Protocol)),
                Ok(_) => break,
            }
        }
        let uri = format!("/api/v1/captions/sources/{}/{after}", self.archive);
        let value = loop {
            match api
                .request(reqwest::Method::GET, &uri, None, None, false)
                .await
            {
                Err(error)
                    if matches!(error.kind, Kind::Transport | Kind::Service) && wake::recent() =>
                {
                    awake.wait(pauses.next(), cancel).await?;
                }
                value => break value?.ok_or_else(|| Error::new(Kind::Protocol))?,
            }
        };
        awake.work();
        let page = serde_json::from_value::<scrapper_core::control::CaptionPage>(value)
            .map_err(|_| Error::new(Kind::Protocol))?
            .sources;
        if page.len() > 16 {
            return Err(Error::new(Kind::Protocol));
        }
        let count = page.len() as u64;
        let mut completed = 0;
        let mut delayed = 0;
        let mut unavailable = 0;
        'page: for item in page {
            cancel.check()?;
            let r = &item.receipt;
            r.validate()?;
            let id = r
                .verified_file_version_id
                .and_then(|v| i64::try_from(v).ok())
                .filter(|v| *v > after && r.state == ReceiptState::Retained)
                .ok_or_else(|| Error::new(Kind::Protocol))?;
            after = id;
            let relative = ArchivePath::stored(self.archive, &item.relative_path)?;
            let file = store
                .resolve(agent, self.archive, &relative)
                .map_err(invalid)?;
            let mut pauses = wake::Pauses::new();
            let route = loop {
                match until_stopped(cancel, routes.next(private_root)).await {
                    Ok(route) => break route,
                    Err(Failure::Cancelled) => return Err(Error::new(Kind::Stopped)),
                    // The network, or the model, is not back yet.
                    Err(Failure::TemporarilyUnavailable) if wake::recent() => {
                        awake.wait(pauses.next(), cancel).await?;
                    }
                    Err(_) => return Err(Error::new(Kind::Bootstrap)),
                }
            };
            awake.work();
            if let Some(target) = &route {
                store
                    .configure(agent, &BatchRoutes::settings(target))
                    .map_err(invalid)?;
            }
            store.enqueue(agent, id).map_err(invalid)?;
            // Keep manual backoff semantics. Automatic local checks cannot consume
            // server lease generations, including when the detector is offline.
            let manual = if route.is_none() {
                let Some(attempt) = store.reserve(agent, now(), Some(id)).map_err(invalid)? else {
                    delayed += 1;
                    continue;
                };
                Some(attempt)
            } else {
                None
            };
            let Some((bytes, mime)) = read_image(Path::new(&file)) else {
                unavailable += 1;
                continue;
            };
            cancel.check()?;
            if route.is_some() {
                if !Decoder::CHECKS_CAPTIONS {
                    return Err(Error::new(Kind::Bootstrap));
                }
                if crate::media::hash_bytes(&bytes)? != r.byte_identity {
                    unavailable += 1;
                    continue;
                }
                let person = if checked_before(r) {
                    Ok(true)
                } else {
                    crate::media::caption_person(pipe, private_root, &bytes, mime, &r.byte_identity)
                        .await
                };
                match person {
                    Ok(true) => cancel.check()?,
                    Ok(false) => {
                        unavailable += 1;
                        continue;
                    }
                    Err(_) => {
                        delayed += 1;
                        continue;
                    }
                }
            }
            let attempt = match manual {
                Some(attempt) => Some(attempt),
                None => store.reserve(agent, now(), Some(id)).map_err(invalid)?,
            };
            // Until when a photo that a sleep interrupted is tried again.
            let mut patience: Option<wake::Instant> = None;
            let mut pauses = wake::Pauses::new();
            let mut next = attempt;
            loop {
                let Some(attempt) = next.take() else {
                    delayed += 1;
                    break;
                };
                let image = Original {
                    receipt: r,
                    bytes: &bytes,
                    mime,
                };
                let approved = route.as_ref().map(|t| format!("{}/api/chat", t.origin));
                let auth = Authorization {
                    approved_endpoint: approved.as_deref().or(self.approved_endpoint.as_deref()),
                    key: self.key.as_deref(),
                };

                let began = wake::mark();
                let tries = store.tries(&attempt).map_err(invalid)?;
                match attempt
                    .clone()
                    .dispatch_measured(
                        &store,
                        api,
                        image,
                        auth,
                        cancel,
                        route.as_ref().map(|t| (private_root, t)),
                    )
                    .await
                {
                    Err(Failure::Cancelled) => return Err(Error::new(Kind::Stopped)),
                    Ok(_) => completed += 1,
                    Err(
                        Failure::NotAuthorized
                        | Failure::ConsentRequired
                        | Failure::InvalidSettings,
                    ) => {
                        pipe.event("Caption authorization failed. Check the model endpoint, transfer approval and key.",true).await?;
                        return Err(Error::new(Kind::Bootstrap));
                    }
                    // Not the photo's fault. It counts as if it had not been tried.
                    Err(failure)
                        if wake::since(began)
                            || (failure == Failure::TemporarilyUnavailable
                                && (wake::recent() || patience.is_some())) =>
                    {
                        if patience.is_none() || wake::since(began) {
                            patience = Some(wake::Instant::now() + SERVER_LEASE);
                        }
                        match store
                            .settle_after_sleep(api, &attempt, tries, &awake, cancel)
                            .await
                        {
                            Ok(true) => completed += 1,
                            Err(Failure::Cancelled) => return Err(Error::new(Kind::Stopped)),
                            // The server frees the photo when its old lease ends. Until
                            // then the same photo waits, and nothing is counted.
                            Ok(false) if patience.is_some_and(|end| wake::Instant::now() < end) => {
                                awake.wait(pauses.next(), cancel).await?;
                                awake.work();
                                next = store.reserve(agent, now(), Some(id)).map_err(invalid)?;
                                continue;
                            }
                            Ok(false) | Err(_) => delayed += 1,
                        }
                    }
                    Err(Failure::Incompatible) => unavailable += 1,
                    Err(Failure::TemporarilyUnavailable) => {
                        // Never re-send this photo. Reconcile any uncertain completion first.
                        if let Some(target) = &route {
                            routes.defer(target.id);
                            if store.reconcile_pending(api, now()).await.is_err() {
                                delayed += 1;
                                break 'page;
                            }
                        }
                        delayed += 1;
                    }
                    Err(_) => delayed += 1,
                }
                break;
            }
        }
        db.execute("INSERT INTO caption_scan VALUES(?1,?2) ON CONFLICT(scope) DO UPDATE SET version=excluded.version",params![cursor,if count<16 {0}else{after}]).map_err(storage)?;
        pipe.event(&format!("Captions: {completed} confirmed, {delayed} waiting or retry limited, {unavailable} unavailable or incompatible. {}",if count<16 {"End of this scan."} else {"Run the next batch to continue."}),delayed+unavailable>0).await?;
        Ok(std::collections::BTreeMap::from([
            ("confirmed".into(), completed),
            ("waiting".into(), delayed),
            ("unavailable".into(), unavailable),
        ]))
    }
}
/// The server kept the photo because of the person check of an app, as a person or as
/// uncertain. Another check here would refuse the uncertain ones.
fn checked_before(receipt: &AssetReceiptSnapshot) -> bool {
    receipt.state == ReceiptState::Retained && receipt.report_id.is_some()
}
fn read_image(path: &Path) -> Option<(Vec<u8>, &'static str)> {
    let bytes = crate::bootstrap::read_archive(path, 20 * 1024 * 1024).ok()?;
    let mime = image_mime(&bytes)?;
    Some((bytes, mime))
}
