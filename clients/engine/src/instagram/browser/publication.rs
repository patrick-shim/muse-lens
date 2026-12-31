//! When a post was published and with whom, before its photos are read.
use super::*;

pub(super) struct PostProvenance {
    pub(super) shortcode: String,
    pub(super) profile: String,
    pub(super) generation: u64,
    pub(super) entry: PostEntry,
    pub(super) profile_click_acknowledged: bool,
    pub(super) association_capture_pending: bool,
    pub(super) association: Option<PostAssociation>,
}
/// Same-visit evidence only: this never enters a journal or a server request.
#[derive(serde::Serialize)]
pub(super) struct PostAssociation {
    pub(super) v: u8,
    pub(super) profile: String,
    pub(super) shortcode: String,
    pub(super) original_author: String,
    pub(super) published_at_utc: String,
}
impl PostAssociation {
    pub(super) fn validate(&self, profile: &str, shortcode: &str) -> Result<()> {
        let canonical = |name: &str| {
            muselens_core::names::profiles::normalize_username(name)
                .is_ok_and(|value| value == name)
        };
        let instant = chrono::DateTime::parse_from_rfc3339(&self.published_at_utc)
            .map_err(|_| Error::new(Kind::Protocol))?;
        if self.v != 1
            || !canonical(&self.profile)
            || !canonical(&self.original_author)
            || self.original_author == self.profile
            || self.shortcode.is_empty()
            || self.shortcode.len() > 64
            || !self
                .shortcode
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
            || self.published_at_utc.len() != 24
            || instant
                .with_timezone(&chrono::Utc)
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
                != self.published_at_utc
        {
            return Err(Error::new(Kind::Protocol));
        }
        if self.profile != profile || self.shortcode != shortcode {
            return Err(Error::new(Kind::Validation));
        }
        Ok(())
    }

    fn verify_publication(&self, publication: &str) -> Result<()> {
        let parse = |value: &str| {
            chrono::DateTime::parse_from_rfc3339(value).map_err(|_| Error::new(Kind::Protocol))
        };
        if parse(&self.published_at_utc)? != parse(publication)? {
            return Err(Error::new(Kind::Validation));
        }
        Ok(())
    }
}
pub(super) fn parse_post_association(
    raw: &str,
    profile: &str,
    shortcode: &str,
    publication: &str,
) -> Result<Option<PostAssociation>> {
    let association = parse_association_tuple(raw, profile, shortcode)?;
    if let Some(association) = &association {
        association.verify_publication(publication)?;
    }
    Ok(association)
}
pub(super) fn parse_association_tuple(
    raw: &str,
    profile: &str,
    shortcode: &str,
) -> Result<Option<PostAssociation>> {
    let value = strict_json::parse(raw.as_bytes(), 1024)?;
    parse_association_value(&value, profile, shortcode)
}
pub(super) fn parse_association_value(
    value: &Value,
    profile: &str,
    shortcode: &str,
) -> Result<Option<PostAssociation>> {
    let object = value
        .as_object()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    match value["kind"].as_str() {
        Some("missing" | "wrong_page") if object.len() == 1 => {
            if value["kind"] == "wrong_page" {
                Err(Error::new(Kind::Validation))
            } else {
                Ok(None)
            }
        }
        Some("association") if object.len() == 2 => {
            let fields = value["association"]
                .as_object()
                .filter(|fields| fields.len() == 5)
                .ok_or_else(|| Error::new(Kind::Protocol))?;
            let field = |key: &str| -> Result<String> {
                fields
                    .get(key)
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| Error::new(Kind::Protocol))
            };
            if fields.get("v").and_then(Value::as_u64) != Some(1) {
                return Err(Error::new(Kind::Protocol));
            }
            let association = PostAssociation {
                v: 1,
                profile: field("profile")?,
                shortcode: field("shortcode")?,
                original_author: field("original_author")?,
                published_at_utc: field("published_at_utc")?,
            };
            association.validate(profile, shortcode)?;
            Ok(Some(association))
        }
        _ => Err(Error::new(Kind::Protocol)),
    }
}
pub(super) fn collaborator_resolver_reply(raw: &str) -> Result<(Value, Option<Value>)> {
    let mut value = strict_json::parse(raw.as_bytes(), 1024)?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    // Only this resolver accepts the optional observation. Removing it cannot
    // grant authority or relax validation of any other field in the reply.
    let diagnostics = object.remove("diagnostics");
    let facts = (|| {
        if object.len() != 1
            || !matches!(object.get("kind")?.as_str(), Some("missing" | "wrong_page"))
        {
            return None;
        }
        let diagnostic = diagnostics.as_ref()?.as_object()?;
        if diagnostic.len() != 2 {
            return None;
        }
        let stage = diagnostic.get("stage")?.as_str()?;
        let stage = RESOLVER_REFUSAL_STAGES
            .iter()
            .copied()
            .find(|known| *known == stage)?;
        let popup = diagnostic.get("popup")?.as_u64()?;
        if !matches!(popup, 0 | 1 | 2 | 4 | 5 | 6 | 7 | 8 | 99) {
            return None;
        }
        Some(json!({"phase":"publication","resolver_stage":stage,"resolver_popup_code":popup}))
    })();
    Ok((value, facts))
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
    pub(super) fn post_association(&self, shortcode: &str) -> Option<&PostAssociation> {
        (self.profile_link_shortcode() == Some(shortcode))
            .then(|| self.provenance.as_ref()?.association.as_ref())
            .flatten()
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
    fn collaborator_capture_pending(&self, shortcode: &str) -> bool {
        self.acknowledged_profile_link(shortcode)
            && self.provenance.as_ref().is_some_and(|proof| {
                proof.association_capture_pending && proof.association.is_none()
            })
    }
    pub async fn publication(&mut self, shortcode: &str) -> Result<String> {
        let result = async {
            let expected = address::post(shortcode);
            let mut deadline = ReadinessDeadline::new(self.settings.media, self.budget_pauses());
            let mut reentered = false;
            let mut last_loading = Vec::new();
            let mut waiting_for_collaborators = false;
            let mut collaborator_association: Option<PostAssociation> = None;
            loop {
                let status = self.status().await?;
                let route = status_route(&status);
                if (collaborator_association.is_some() || waiting_for_collaborators)
                    && route.as_deref() != Some(expected.as_str())
                {
                    self.trace_publication(shortcode, "refuse", "wrong_page", "rejected");
                    return Err(Error::new(Kind::Validation));
                }
                if route.as_deref().is_some_and(|route| route != expected) {
                    self.reenter_publication(shortcode, &status, reentered)
                        .await?;
                    reentered = true;
                    deadline = ReadinessDeadline::new(self.settings.media, self.budget_pauses());
                    continue;
                }
                if waiting_for_collaborators && deadline.expired(self.budget_pauses()) {
                    self.trace_publication(shortcode, "refuse", "wrong_owner", "rejected");
                    return Err(Error::new(Kind::Validation));
                }
                let v = self
                    .json(&scripts::publication_with_association(
                        &self.settings.profile,
                        shortcode,
                        self.profile_link_shortcode() == Some(shortcode),
                        collaborator_association
                            .as_ref()
                            .or_else(|| self.post_association(shortcode)),
                    )?)
                    .await?;
                if waiting_for_collaborators && deadline.expired(self.budget_pauses()) {
                    self.trace_publication(shortcode, "refuse", "wrong_owner", "rejected");
                    return Err(Error::new(Kind::Validation));
                }
                if matches!(
                    v["kind"].as_str(),
                    Some("wrong_page" | "wrong_owner" | "collaborator_summary")
                ) && v.as_object().is_none_or(|object| object.len() != 1)
                {
                    return Err(Error::new(Kind::Protocol));
                }
                if v["kind"] == "wrong_page" {
                    if collaborator_association.is_some() || waiting_for_collaborators {
                        self.trace_publication(shortcode, "refuse", "wrong_page", "rejected");
                        return Err(Error::new(Kind::Validation));
                    }
                    let status = self.status().await?;
                    self.reenter_publication(shortcode, &status, reentered)
                        .await?;
                    reentered = true;
                    deadline = ReadinessDeadline::new(self.settings.media, self.budget_pauses());
                    continue;
                }
                if v["kind"] == "wrong_owner" {
                    // The original author can render before the summary and
                    // its publication evidence. Only an acknowledged visit may
                    // wait for those reads, and it still grants no association.
                    if collaborator_association.is_none()
                        && route.as_deref() == Some(expected.as_str())
                        && self.collaborator_capture_pending(shortcode)
                        && !deadline.expired(self.budget_pauses())
                    {
                        if !waiting_for_collaborators {
                            self.trace_publication(shortcode, "observe", "wrong_owner", "unknown");
                        }
                        waiting_for_collaborators = true;
                        self.wait(self.settings.poll).await?;
                        continue;
                    }
                    self.trace_publication(shortcode, "refuse", "wrong_owner", "rejected");
                    return Err(Error::new(Kind::Validation));
                }
                if v["kind"] == "collaborator_summary" {
                    collaborator_association = Some(
                        self.resolve_collaborator_association(
                            shortcode,
                            &expected,
                            waiting_for_collaborators.then_some(&mut deadline),
                        )
                        .await?,
                    );
                    waiting_for_collaborators = false;
                    continue;
                }
                if v["kind"] == "publication" {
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
                        self.keep_association(
                            shortcode,
                            &published,
                            collaborator_association.take(),
                        )
                        .await?;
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
    /// The names a post shares are kept with the visit, once its date is known.
    async fn keep_association(
        &mut self,
        shortcode: &str,
        published: &str,
        association: Option<PostAssociation>,
    ) -> Result<()> {
        if let Some(association) = association {
            if let Err(error) = association.verify_publication(published) {
                self.trace_publication(shortcode, "refuse", "association_invalid", "rejected");
                return Err(error);
            }
            let proof = self
                .provenance
                .as_mut()
                .ok_or_else(|| Error::new(Kind::Validation))?;
            proof.association = Some(association);
            return Ok(());
        }
        if self.profile_link_shortcode() == Some(shortcode)
            && self
                .provenance
                .as_ref()
                .is_some_and(|proof| proof.association_capture_pending)
        {
            if let Some(proof) = self.provenance.as_mut() {
                proof.association_capture_pending = false;
            }
            let captured = async {
                let capture = self
                    .evaluate(&scripts::association(&self.settings.profile, shortcode)?)
                    .await?;
                parse_post_association(&capture, &self.settings.profile, shortcode, published)
            }
            .await;
            let association = match captured {
                Ok(association) => association,
                Err(error) => {
                    if matches!(error.kind, Kind::Validation | Kind::Protocol) {
                        self.trace_publication(
                            shortcode,
                            "refuse",
                            "association_invalid",
                            "rejected",
                        );
                    }
                    self.provenance = None;
                    return Err(error);
                }
            };
            if let Some(proof) = self.provenance.as_mut() {
                proof.association = association;
            }
        }
        Ok(())
    }
    async fn resolve_collaborator_association(
        &mut self,
        shortcode: &str,
        expected: &str,
        mut deadline: Option<&mut ReadinessDeadline>,
    ) -> Result<PostAssociation> {
        if !self.collaborator_capture_pending(shortcode) {
            self.trace_publication(shortcode, "refuse", "association_invalid", "rejected");
            return Err(Error::new(Kind::Validation));
        }
        // A rest has to be over before the time limit of the script is fixed.
        self.admit(Action::Carousel).await?;
        let status = self.status().await?;
        if status_route(&status).as_deref() != Some(expected) {
            self.trace_publication(shortcode, "refuse", "wrong_page", "rejected");
            return Err(Error::new(Kind::Validation));
        }
        let readiness_cutoff_unix_ms = if let Some(deadline) = deadline.as_deref_mut() {
            let wall_time = SystemTime::now();
            let remaining = deadline.remaining(self.budget_pauses());
            if remaining.as_millis() == 0 {
                self.trace_publication(shortcode, "refuse", "wrong_owner", "rejected");
                return Err(Error::new(Kind::Validation));
            }
            // Capture an absolute cutoff before dispatch. Host queueing cannot
            // renew the remaining monotonic readiness allowance.
            Some(
                wall_time
                    .duration_since(UNIX_EPOCH)
                    .ok()
                    .and_then(|elapsed| elapsed.checked_add(remaining))
                    .and_then(|cutoff| u64::try_from(cutoff.as_millis()).ok())
                    .ok_or_else(|| Error::new(Kind::Protocol))?,
            )
        } else {
            None
        };
        let script = scripts::resolve_collaborators(
            &self.settings.profile,
            shortcode,
            readiness_cutoff_unix_ms,
        )?;
        let proof = self
            .provenance
            .as_mut()
            .ok_or_else(|| Error::new(Kind::Validation))?;
        proof.association_capture_pending = false;
        let result = async {
            let raw = self.act(Action::Carousel, &script).await?;
            let (value, facts) = collaborator_resolver_reply(&raw)?;
            let association = parse_association_value(&value, &self.settings.profile, shortcode)
                .and_then(|tuple| tuple.ok_or_else(|| Error::new(Kind::Validation)));
            if let (Err(_), Some(facts)) = (&association, facts) {
                self.pipe.trace(
                    "navigation",
                    "observe",
                    "warning",
                    json!({"shortcode":shortcode,"generation":self.generation}),
                    facts,
                    None,
                );
            }
            if association.is_ok()
                && deadline.is_some_and(|deadline| deadline.expired(self.budget_pauses()))
            {
                return Err(Error::new(Kind::Validation)
                    .at_local_operation(LocalOperation::CollaboratorVerification));
            }
            association.map_err(|error| {
                if error.kind == Kind::Validation
                    && matches!(value["kind"].as_str(), Some("missing" | "wrong_page"))
                {
                    return error.at_local_operation(LocalOperation::CollaboratorVerification);
                }
                error
            })
        }
        .await;
        if let Err(error) = &result {
            let reason = if error.kind == Kind::PipeTimeout {
                "unknown_acknowledgement"
            } else {
                "association_invalid"
            };
            self.trace_publication(shortcode, "refuse", reason, "rejected");
            self.provenance = None;
        }
        result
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
                "profile_proven":self.profile_link_shortcode()==Some(shortcode),
                "association_present":self.post_association(shortcode).is_some()}),
            None,
        );
    }
}
