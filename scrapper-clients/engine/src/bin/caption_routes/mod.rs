pub(super) mod desk;
pub(super) mod history;
pub(super) mod judge;
pub(super) mod pass;
pub(super) mod report;
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
/// Each takes about two seconds, and the longest check of the app about seventy.
const BUSY_TRIES: usize = 45;
#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Book {
    pub slots: [Option<Config>; 4],
    pub threshold: Option<u32>,
    /// Left out while the owner has decided nothing.
    #[serde(default)]
    pub choice: Option<Choice>,
}
/// Which computers write, and in which order. Slots that are not named come last.
#[derive(Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Choice {
    pub mode: Mode,
    pub order: Vec<usize>,
}
#[derive(Clone, Copy, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Mode {
    /// The first one that is fast enough.
    Auto,
    /// No photo leaves this computer.
    Own,
    /// Only the named ones, however slow they are.
    Chosen,
}
impl Book {
    pub fn load(dir: &Path) -> Result<Self> {
        let b: Self = serde_json::from_slice(&bootstrap::read_regular(
            &dir.join("config.json"),
            16384,
            true,
        )?)?;
        let first = b.slots.iter().flatten().next().ok_or("empty")?;
        if b.threshold.is_some_and(|n| !(1..=300).contains(&n)) {
            return Err("threshold".into());
        }
        if b.choice.as_ref().is_some_and(|c| {
            c.order.iter().any(|n| *n > 3)
                || (1..c.order.len()).any(|n| c.order[..n].contains(&c.order[n]))
                || (c.mode == Mode::Chosen && c.order.is_empty())
        }) {
            return Err("choice".into());
        }
        for (n, slot) in b.slots.iter().enumerate() {
            let Some(c) = slot else { continue };
            c.origin()?;
            if c.archive != first.archive
                || (n == 3) != (c.kind()? != Provider::Ollama)
                || b.slots[..n]
                    .iter()
                    .flatten()
                    .any(|a| a.account() == c.account())
            {
                return Err("slot".into());
            }
        }
        Ok(b)
    }
    pub fn archive(&self) -> Uuid {
        self.slots.iter().flatten().next().unwrap().archive
    }
}
impl Config {
    pub fn wire(&self) -> &str {
        self.provider.as_deref().unwrap_or("ollama")
    }
    fn token(&self) -> Result<Option<String>> {
        if self.keyed {
            return Ok(Some(former::caption_key(&self.account())?));
        }
        if matches!(self.wire(), "openai" | "claude" | "foundry") {
            return Err("missing key".into());
        }
        Ok(None)
    }
    fn auth(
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
    async fn probe(&self, http: &reqwest::Client, key: Option<&str>) -> Result<()> {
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
        let mime =
            scrapper_client_engine::captions::image_mime(bytes).ok_or(Failure::Incompatible)?;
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
        let sent=req.header("Content-Type","application/json").body(json!({"model":self.model,"max_tokens":240,"messages":[{"role":"user","content":[{"type":"image","source":{"type":"base64","media_type":mime,"data":STANDARD.encode(bytes)}},{"type":"text","text":scrapper_core::training::PROMPT}]}]}).to_string()).send().await;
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
        Ok((scrapper_client_engine::captions::training_text(body)?, None))
    }
}
use scrapper_client_engine::caption_routing::{self, Plan, Target};
impl Book {
    pub fn needs_certificates(&self) -> bool {
        self.slots
            .iter()
            .flatten()
            .any(|c| c.origin().is_ok_and(|origin| origin.starts_with("https:")))
    }
    pub fn targets(&self) -> Vec<Target> {
        self.slots
            .iter()
            .take(3)
            .enumerate()
            .filter_map(|(id, c)| {
                let c = c.as_ref()?;
                Some(Target {
                    id,
                    origin: c.origin().ok()?.to_owned(),
                    model: c.model.clone(),
                    digest: c.digest.clone(),
                })
            })
            .collect()
    }
    fn mode(&self) -> Mode {
        self.choice.as_ref().map_or(Mode::Auto, |c| c.mode)
    }
    /// The computers that a photo may be sent to.
    fn allowed(&self) -> Vec<Target> {
        let mut targets = self.targets();
        targets.retain(|t| match self.mode() {
            Mode::Auto => true,
            Mode::Own => caption_routing::is_own(t),
            Mode::Chosen => self.names(t.id),
        });
        targets
    }
    fn names(&self, slot: usize) -> bool {
        self.choice
            .as_ref()
            .is_some_and(|c| c.order.contains(&slot))
    }
    fn allows_hosted(&self) -> bool {
        match self.mode() {
            Mode::Auto => true,
            Mode::Own => false,
            Mode::Chosen => self.names(3),
        }
    }
    /// Only the automatic choice passes over a slow computer.
    fn limit(&self) -> Option<u32> {
        self.threshold.filter(|_| self.mode() == Mode::Auto)
    }
    /// Puts the order of the owner over the one that was found out.
    fn arrange(&self, mut plan: Plan) -> Plan {
        let Some(choice) = self.choice.as_ref().filter(|c| !c.order.is_empty()) else {
            return plan;
        };
        let late = |id: usize| {
            choice.mode == Mode::Auto
                && plan
                    .observations
                    .iter()
                    .any(|o| o.id == id && o.reason == "slow_local")
        };
        let place = |id: usize| choice.order.iter().position(|n| *n == id).unwrap_or(4);
        plan.order.sort_by_key(|id| (late(*id), place(*id)));
        plan
    }
}
#[derive(Default)]
pub(super) struct Router {
    plan: Option<Plan>,
    failed: [Option<Instant>; 4],
    pub reasons: Vec<String>,
}
impl Router {
    /// Looks at every saved computer, also at those that are not used at present.
    pub async fn survey(dir: &Path, b: &Book) -> Plan {
        let plan = caption_routing::discover(dir, &b.targets(), b.limit()).await;
        let allowed: Vec<_> = b.allowed().iter().map(|t| t.id).collect();
        let mut plan = b.arrange(plan);
        plan.order.retain(|id| allowed.contains(id));
        plan
    }
    async fn discover(&mut self, dir: &Path, b: &Book) -> Plan {
        let mut plan = caption_routing::discover(dir, &b.allowed(), b.limit()).await;
        // The app looks at the same computers. Its check ends by itself.
        for _ in 0..BUSY_TRIES {
            if !plan.is_busy() {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
            plan = caption_routing::discover(dir, &b.allowed(), b.limit()).await;
        }
        let plan = b.arrange(plan);
        self.accept_plan(&plan, Instant::now());
        self.plan = Some(plan.clone());
        plan
    }
    fn accept_plan(&mut self, plan: &Plan, now: Instant) {
        for (id, until) in self.failed.iter_mut().enumerate() {
            if until.is_some_and(|deadline| now >= deadline) {
                // Expiry alone grants no permission. Ollama must reappear in a
                // successful shared plan; hosted recovery still needs its probe.
                *until = if id == 3 || plan.order.contains(&id) {
                    None
                } else {
                    Some(now + Duration::from_secs(30))
                };
            }
        }
    }
    fn refresh_due(&self, now: Instant) -> bool {
        self.plan.is_none()
            || self
                .failed
                .iter()
                .flatten()
                .any(|deadline| now >= *deadline)
    }
    pub fn completed(&mut self, dir: &Path, b: &Book, n: usize, ms: u64) {
        if let Some(target) = b.targets().iter().find(|t| t.id == n) {
            caption_routing::record(dir, target, ms);
        }
        self.plan = None;
    }
    pub fn failed(&mut self, n: usize) {
        self.failed[n] = Some(Instant::now() + Duration::from_secs(30));
        self.plan = None;
    }
    fn order(&self, b: &Book) -> Vec<usize> {
        let order: Vec<_> = self
            .plan
            .as_ref()
            .map(|p| p.order.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|i| *i < 3 && self.failed[*i].is_none() && b.slots[*i].is_some())
            .collect();
        order
    }
    /// The first of these computers that answers.
    pub async fn select(
        &mut self,
        dir: &Path,
        b: &Book,
        http: &reqwest::Client,
        wanted: &[usize],
    ) -> Found {
        if self.refresh_due(Instant::now()) {
            self.discover(dir, b).await;
        }
        self.reasons = self
            .plan
            .as_ref()
            .map(|p| {
                p.observations
                    .iter()
                    .map(|o| format!("#{} {}", o.id + 1, o.reason))
                    .collect()
            })
            .unwrap_or_default();
        let order = self.order(b);
        // A failure below forgets the plan, and these are still there.
        let others = order.iter().any(|i| !wanted.contains(i));
        for i in order.into_iter().filter(|i| wanted.contains(i)) {
            let Some(c) = b.slots[i].as_ref() else {
                continue;
            };
            let Ok(key) = c.token() else {
                self.reasons.push(format!("#{} key unavailable", i + 1));
                continue;
            };
            match timeout(Duration::from_secs(6), c.probe(http, key.as_deref())).await {
                Ok(Ok(())) => return Found::Computer(i, key),
                _ => {
                    self.reasons
                        .push(format!("#{} model unavailable or changed", i + 1));
                    self.failed(i);
                }
            }
        }
        let hosted = b.allows_hosted() && self.plan.as_ref().is_none_or(Plan::allows_hosted);
        // Hosted dispatch is permitted only after every eligible Ollama failed.
        if hosted
            && self.failed[3].is_none()
            && let Some(c) = b.slots[3].as_ref()
        {
            if !wanted.contains(&3) {
                return Found::Others;
            }
            if let Ok(key) = c.token()
                && matches!(
                    timeout(Duration::from_secs(6), c.probe(http, key.as_deref())).await,
                    Ok(Ok(()))
                )
            {
                return Found::Computer(3, key);
            }
            self.reasons.push("#4 hosted service unavailable".into());
            self.failed(3);
        }
        if others { Found::Others } else { Found::Nobody }
    }
}
pub(super) enum Found {
    Computer(usize, Option<String>),
    /// None of the wanted ones, but another one is there.
    Others,
    Nobody,
}

/// The caption computers of the settings, for one pass.
pub(super) struct Computers<'a> {
    dir: &'a Path,
    book: Book,
    router: Router,
    http: reqwest::Client,
    key: Option<String>,
}
impl<'a> Computers<'a> {
    pub fn new(dir: &'a Path, book: Book) -> Result<Self> {
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .tls_built_in_root_certs(book.needs_certificates())
            .timeout(Duration::from_secs(12))
            .build()?;
        Ok(Self {
            dir,
            book,
            router: Router::default(),
            http,
            key: None,
        })
    }
}
impl pass::Writers for Computers<'_> {
    fn permitted(&self) -> Vec<pass::Computer> {
        let own = self.book.allowed().into_iter().map(|t| t.id);
        own.chain(self.book.allows_hosted().then_some(3))
            .filter_map(|slot| {
                let c = self.book.slots[slot].as_ref()?;
                Some(pass::Computer {
                    slot,
                    provider: c.kind().ok()?,
                    wire: c.wire().to_owned(),
                    origin: c.origin().ok()?.to_owned(),
                    model: c.model.clone(),
                    digest: c.digest.clone(),
                    account: c.account(),
                })
            })
            .collect()
    }
    fn changed(&self) -> bool {
        Book::load(self.dir).ok().as_ref() != Some(&self.book)
    }
    async fn choose(&mut self, wanted: &[usize]) -> pass::Chosen {
        match self
            .router
            .select(self.dir, &self.book, &self.http, wanted)
            .await
        {
            Found::Computer(slot, key) => {
                self.key = key;
                pass::Chosen::Computer(slot)
            }
            Found::Others => pass::Chosen::Others,
            Found::Nobody => pass::Chosen::Nobody,
        }
    }
    fn reasons(&self) -> &[String] {
        &self.router.reasons
    }
    async fn write(
        &mut self,
        slot: usize,
        bytes: &[u8],
        recipe: Recipe,
        watch: Watch<'_>,
    ) -> std::result::Result<(String, Option<u64>), Failure> {
        let config = self.book.slots[slot].as_ref();
        config
            .ok_or(Failure::InvalidSettings)?
            .infer(self.key.as_deref(), bytes, recipe, Some(watch))
            .await
    }
    fn completed(&mut self, slot: usize, ms: u64) {
        self.router.completed(self.dir, &self.book, slot, ms);
    }
    fn failed(&mut self, slot: usize) {
        self.router.failed(slot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn book() -> Book {
        Book {
            slots: std::array::from_fn(|_| None),
            threshold: None,
            choice: None,
        }
    }
    #[test]
    fn the_owner_says_who_writes_and_who_comes_first() {
        let mut b = book();
        for (id, origin) in [
            None,
            Some("http://10.1.2.3:11434"),
            Some("http://10.1.2.4:11434"),
        ]
        .into_iter()
        .enumerate()
        {
            let mut config = Config {
                archive: Uuid::nil(),
                provider: Some("ollama".into()),
                keyed: false,
                model: "fixture".into(),
                digest: "a".repeat(64),
                origin: origin.map(str::to_owned),
                approved: None,
            };
            config.approved = origin.map(|_| format!("{}/{}", config.account(), config.digest));
            b.slots[id] = Some(config);
        }
        b.threshold = Some(6);
        let found = |own: &str| Plan {
            order: vec![0, 1, 2],
            observations: vec![caption_routing::Observation {
                id: 0,
                local: true,
                reason: own.into(),
                ms: Some(1),
            }],
        };
        let who = |b: &Book| b.allowed().iter().map(|t| t.id).collect::<Vec<_>>();
        let choose = |mode, order: &[usize]| {
            Some(Choice {
                mode,
                order: order.to_vec(),
            })
        };
        assert_eq!(
            (who(&b), b.limit(), b.allows_hosted()),
            (vec![0, 1, 2], Some(6), true)
        );
        assert_eq!(b.arrange(found("ready")).order, [0, 1, 2]);
        b.choice = choose(Mode::Auto, &[2, 0, 1]);
        assert_eq!(b.arrange(found("ready")).order, [2, 0, 1]);
        // Too slow comes last, whatever the order says.
        assert_eq!(b.arrange(found("slow_local")).order, [2, 1, 0]);
        b.choice = choose(Mode::Own, &[]);
        assert_eq!(
            (who(&b), b.limit(), b.allows_hosted()),
            (vec![0], None, false)
        );
        b.choice = choose(Mode::Chosen, &[2, 0]);
        assert_eq!(
            (who(&b), b.limit(), b.allows_hosted()),
            (vec![0, 2], None, false)
        );
        assert_eq!(b.arrange(found("slow_local")).order, [2, 0, 1]);
    }
    #[test]
    fn excludes_unselected_and_failed_routes_without_local_retry() {
        let mut b = book();
        for id in 0..3 {
            b.slots[id] = Some(Config {
                archive: Uuid::nil(),
                provider: Some("ollama".into()),
                keyed: false,
                model: "fixture".into(),
                digest: "a".repeat(64),
                origin: None,
                approved: None,
            });
        }
        let mut router = Router {
            plan: Some(Plan {
                order: vec![2, 1],
                observations: vec![],
            }),
            ..Router::default()
        };
        assert_eq!(router.order(&b), vec![2, 1]);
        router.failed[2] = Some(Instant::now() + Duration::from_secs(30));
        assert_eq!(router.order(&b), vec![1]);
        router.failed[1] = Some(Instant::now() + Duration::from_secs(30));
        assert!(router.order(&b).is_empty());
    }
    /// The one that is through with this photo still writes the others.
    #[tokio::test]
    async fn a_wanted_computer_that_does_not_answer_is_not_the_absence_of_all() {
        let mut b = book();
        let config = |origin: &str, provider: &str| {
            let mut c = Config {
                archive: Uuid::nil(),
                provider: Some(provider.into()),
                keyed: false,
                model: "fixture".into(),
                digest: "a".repeat(64),
                origin: Some(origin.into()),
                approved: None,
            };
            if provider != "ollama" {
                c.digest = c.account();
            }
            c
        };
        b.slots[0] = Some(config("http://127.0.0.1:11434", "ollama"));
        // Nothing listens at either.
        b.slots[1] = Some(config("http://127.0.0.1:9", "ollama"));
        b.slots[3] = Some(config(
            "http://127.0.0.1:9/v1/chat/completions",
            "open_ai_compatible",
        ));
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        for (order, wanted, others) in [
            (vec![0], vec![3], true),
            (vec![0, 1], vec![1], true),
            (vec![0, 1], vec![1, 3], true),
            (vec![1], vec![1, 3], false),
        ] {
            let mut router = Router {
                plan: Some(Plan {
                    order,
                    observations: vec![],
                }),
                ..Router::default()
            };
            let found = router.select(Path::new("/"), &b, &http, &wanted).await;
            assert!(match found {
                Found::Others => others,
                Found::Nobody => !others,
                Found::Computer(..) => false,
            });
        }
    }
    #[test]
    fn expired_failure_requires_successful_shared_reprobe() {
        let now = Instant::now();
        let mut router = Router {
            plan: Some(Plan {
                order: vec![],
                observations: vec![],
            }),
            ..Router::default()
        };
        router.failed[1] = Some(now + Duration::from_secs(30));
        assert!(!router.refresh_due(now));
        let later = now + Duration::from_secs(31);
        assert!(router.refresh_due(later));
        router.accept_plan(
            &Plan {
                order: vec![2],
                observations: vec![],
            },
            later,
        );
        assert!(router.failed[1].is_some());
        assert!(!router.refresh_due(later));
        let recovered = later + Duration::from_secs(31);
        router.accept_plan(
            &Plan {
                order: vec![1, 2],
                observations: vec![],
            },
            recovered,
        );
        assert!(router.failed[1].is_none());
    }
    /// The app holds the lock while it looks at the same computers. That is no failure.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_running_check_of_the_app_is_waited_for() {
        use std::os::unix::fs::PermissionsExt;
        let temporary = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(temporary.path()).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut b = book();
        // Nothing listens there, which is a real answer about this computer.
        b.slots[0] = Some(Config {
            archive: Uuid::nil(),
            provider: Some("ollama".into()),
            keyed: false,
            model: "fixture".into(),
            digest: "a".repeat(64),
            origin: Some("http://127.0.0.1:9".into()),
            approved: None,
        });
        let held = Directory::open(&dir, false)
            .unwrap()
            .open_file("caption-routing.lock".as_ref(), true, true)
            .unwrap();
        held.try_lock().unwrap();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            drop(held);
        });
        let busy = caption_routing::discover(&dir, &b.targets(), None).await;
        assert!(busy.is_busy());
        let plan = Router::default().discover(&dir, &b).await;
        assert!(!plan.is_busy());
        assert_eq!(plan.observations[0].reason, "offline");
    }
}
