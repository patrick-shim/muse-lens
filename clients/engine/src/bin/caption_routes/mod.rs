pub(super) mod arrivals;
mod asking;
pub(super) mod book;
pub(super) mod desk;
pub(super) mod history;
pub(super) mod judge;
pub(super) mod pass;
mod queue;
pub(super) mod report;
use super::*;
use book::Book;
/// Each takes about two seconds, and the longest check of the app about seventy.
const BUSY_TRIES: usize = 45;
use muselens_client_engine::captions::caption_routing::{self, Plan, Target};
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
mod tests;
