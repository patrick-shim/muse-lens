//! When a post was published, before its photos are read.
use super::*;

pub(super) struct PostProvenance {
    pub(super) shortcode: String,
    pub(super) profile: String,
    pub(super) generation: u64,
    pub(super) entry: PostEntry,
    pub(super) profile_click_acknowledged: bool,
}
/// When the post was published, if everything the page says of it agrees.
fn one_moment(v: &Value) -> Result<Option<String>> {
    let candidates = v["candidates"]
        .as_array()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let mut instants = BTreeSet::new();
    for c in candidates {
        if !matches!(
            c["source"].as_str(),
            Some("permalink_time" | "structured_meta")
        ) {
            return Err(Error::new(Kind::Protocol));
        }
        let timestamp = c["timestamp"]
            .as_str()
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        let parsed = chrono::DateTime::parse_from_rfc3339(timestamp)
            .map_err(|_| Error::new(Kind::Publication))?;
        instants.insert(
            parsed
                .with_timezone(&chrono::Utc)
                .to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
        );
    }
    let first = instants.pop_first();
    Ok(first.filter(|_| instants.is_empty()))
}

impl Browser {
    pub(super) fn proven_shortcode(&self) -> Option<&str> {
        self.provenance
            .as_ref()
            .filter(|proof| {
                !self.closed
                    && proof.generation == self.generation
                    && proof.profile == self.settings.profile
            })
            .map(|proof| proof.shortcode.as_str())
    }
    pub(super) fn profile_link_shortcode(&self) -> Option<&str> {
        self.proven_shortcode().filter(|_| {
            self.provenance
                .as_ref()
                .is_some_and(|proof| proof.entry == PostEntry::ProfileLink)
        })
    }
    fn acknowledged_profile_link(&self, shortcode: &str) -> bool {
        self.profile_link_shortcode() == Some(shortcode)
            && self
                .provenance
                .as_ref()
                .is_some_and(|proof| proof.profile_click_acknowledged)
    }
    pub async fn publication(&mut self, shortcode: &str) -> Result<String> {
        let result = async {
            let expected = address::post(shortcode);
            let mut deadline = ReadinessDeadline::new(self.settings.media, self.budget_pauses());
            let mut reentered = false;
            let mut last_loading = Vec::new();
            loop {
                let status = self.status().await?;
                let route = status_route(&status);
                if route.as_deref().is_some_and(|route| route != expected) {
                    self.reenter_publication(shortcode, &status, reentered)
                        .await?;
                    reentered = true;
                    deadline = ReadinessDeadline::new(self.settings.media, self.budget_pauses());
                    continue;
                }
                let v = self
                    .json(&scripts::publication(
                        &self.settings.profile,
                        shortcode,
                        self.profile_link_shortcode() == Some(shortcode),
                    )?)
                    .await?;
                if matches!(v["kind"].as_str(), Some("wrong_page" | "wrong_owner"))
                    && v.as_object().is_none_or(|object| object.len() != 1)
                {
                    return Err(Error::new(Kind::Protocol));
                }
                if v["kind"] == "wrong_page" {
                    let status = self.status().await?;
                    self.reenter_publication(shortcode, &status, reentered)
                        .await?;
                    reentered = true;
                    deadline = ReadinessDeadline::new(self.settings.media, self.budget_pauses());
                    continue;
                }
                if v["kind"] == "wrong_owner" {
                    // One name alone is no proof. The page may still be filled, and then the post
                    // is one that could not be read.
                    self.refuse_other_author(shortcode).await?;
                    let loading = vec!["wrong_owner"];
                    if last_loading != loading {
                        self.trace_publication(shortcode, "observe", "wrong_owner", "unknown");
                    }
                    last_loading = loading;
                } else if v["kind"] == "publication" {
                    if let Err(error) = owners(&v, &self.settings.profile) {
                        let reason = if v["owners"]
                            .as_array()
                            .is_some_and(|owners| !owners.is_empty())
                        {
                            "wrong_owner"
                        } else {
                            "missing_post_owner"
                        };
                        self.trace_publication(shortcode, "refuse", reason, "rejected");
                        return Err(error);
                    }
                    if let Some(published) = one_moment(&v)? {
                        return Ok(published);
                    }
                    let conflict = vec!["conflicting_publication_timestamp"];
                    if last_loading != conflict {
                        self.trace_publication(
                            shortcode,
                            "observe",
                            "conflicting_publication_timestamp",
                            "unknown",
                        );
                    }
                    last_loading = conflict;
                } else if v["kind"] == "loading" {
                    let (reason, detail) = publication_loading(&v);
                    let loading = reason
                        .into_iter()
                        .chain(detail)
                        .chain(author_pair_shape(&v))
                        .collect::<Vec<_>>();
                    if last_loading != loading {
                        for reason in &loading {
                            self.trace_publication(shortcode, "observe", reason, "unknown");
                        }
                    }
                    last_loading = loading;
                } else {
                    return Err(Error::new(Kind::Protocol));
                }
                if deadline.expired(self.budget_pauses()) {
                    return Err(Error::new(Kind::Publication));
                }
                self.wait(self.settings.poll).await?;
            }
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::Publication))
    }
    async fn reenter_publication(
        &mut self,
        shortcode: &str,
        status: &Value,
        reentered: bool,
    ) -> Result<()> {
        let selected_profile = address::profile(&self.settings.profile);
        let acknowledged = self.acknowledged_profile_link(shortcode);
        if !acknowledged || status_route(status).as_deref() != Some(&selected_profile) {
            self.trace_publication(shortcode, "refuse", "wrong_page", "rejected");
            return Err(Error::new(Kind::Validation));
        }
        if reentered {
            self.trace_publication(shortcode, "refuse", "wrong_page", "deferred");
            return Err(Error::new(Kind::Publication));
        }
        self.trace_publication(shortcode, "decision", "wrong_page", "unknown");
        self.open_profile_link(shortcode, true, None).await
    }
    pub(super) fn trace_publication(
        &self,
        shortcode: &str,
        event: &str,
        reason: &str,
        outcome: &str,
    ) {
        self.pipe.trace(
            "navigation",
            event,
            "warning",
            json!({"shortcode":shortcode,"generation":self.generation}),
            json!({"phase":"publication","reason":reason,"outcome":outcome,
                "profile_proven":self.profile_link_shortcode()==Some(shortcode)}),
            None,
        );
    }
}
