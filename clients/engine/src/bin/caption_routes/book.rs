//! The computers that may write, as the owner saved them, and which of them come first.
use super::*;

#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Book {
    pub slots: [Option<Config>; 4],
    pub threshold: Option<u32>,
    /// Left out while the owner has decided nothing.
    #[serde(default)]
    pub choice: Option<Choice>,
}
/// Which computers write, and in which order. Slots that are not named come last.
#[derive(Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Choice {
    pub mode: Mode,
    pub order: Vec<usize>,
}
#[derive(Clone, Copy, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode {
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
    pub fn mode(&self) -> Mode {
        self.choice.as_ref().map_or(Mode::Auto, |c| c.mode)
    }
    /// The computers that a photo may be sent to.
    pub fn allowed(&self) -> Vec<Target> {
        let mut targets = self.targets();
        targets.retain(|t| match self.mode() {
            Mode::Auto => true,
            Mode::Own => caption_routing::is_own(t),
            Mode::Chosen => self.names(t.id),
        });
        targets
    }
    pub fn names(&self, slot: usize) -> bool {
        self.choice
            .as_ref()
            .is_some_and(|c| c.order.contains(&slot))
    }
    pub fn allows_hosted(&self) -> bool {
        match self.mode() {
            Mode::Auto => true,
            Mode::Own => false,
            Mode::Chosen => self.names(3),
        }
    }
    /// Only the automatic choice passes over a slow computer.
    pub fn limit(&self) -> Option<u32> {
        self.threshold.filter(|_| self.mode() == Mode::Auto)
    }
    /// Puts the order of the owner over the one that was found out.
    pub fn arrange(&self, mut plan: Plan) -> Plan {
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
