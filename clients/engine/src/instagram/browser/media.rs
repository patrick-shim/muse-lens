//! One photo of a post, once it is really there, and the way to the next one.
use super::*;

#[derive(Clone)]
pub struct Observation {
    pub shortcode: String,
    pub pin_state: String,
    pub position: i64,
    pub membership_state: MembershipState,
}
#[derive(Clone)]
pub struct Media {
    pub kind: String,
    pub signature: String,
    pub next: bool,
    pub url: Option<String>,
    /// So wide the page says that the photo at `url` is.
    pub width: Option<u32>,
    pub offer: Offer,
}
/// The widths in which a page has a photo. Only for the log.
#[derive(Clone, Default, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Offer {
    pub(super) listed: Vec<u32>,
    pub(super) data: Vec<u32>,
    /// What the owner of the photo sent, when the page knows it.
    pub(super) original: u32,
    /// The size of what the page shows, of its place, and what the page says about that place.
    pub(super) natural: u32,
    pub(super) place: u32,
    pub(super) sizes: String,
    pub(super) page: u32,
    /// Hundredths of a pixel of the screen for one of the page.
    pub(super) sharp: u32,
    /// Where the page data was, and how many files it had of this photo.
    pub(super) from: Vec<OfferSource>,
    pub(super) count: u32,
    /// How many stores of the page were asked, because nothing else had the original size.
    pub(super) stores: u32,
    /// Sizes that the page has of this photo, but in a file of another name. They are not taken.
    pub(super) renamed: Vec<u32>,
    /// Files of this photo of which the page does not tell the width.
    pub(super) widthless: u32,
    /// Whether the post lies over another page.
    pub(super) over: bool,
    /// What the page keeps of the screen in its two cookies for it.
    pub(super) dpr: String,
    pub(super) wd: String,
    /// Why the list of the image told nothing.
    pub(super) why: Option<OfferGap>,
}
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum OfferSource {
    /// What the page came with.
    Document,
    /// What it was drawn from, also when that came later.
    Drawn,
    /// Another answer that the page got.
    Stored,
}
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum OfferGap {
    NoAddress,
    NoList,
    OtherPhoto,
    NoWidths,
    TooLong,
}
impl Media {
    /// What was there and what is taken. A warning when nobody knows whether it is the largest,
    /// and when it is smaller than what the owner of the photo sent.
    pub(super) fn offered(&self) -> (String, bool) {
        let widths = |all: &[u32]| {
            let all: Vec<_> = all.iter().map(u32::to_string).collect();
            if all.is_empty() {
                "none".into()
            } else {
                all.join(" ")
            }
        };
        let Offer {
            listed,
            data,
            original,
            natural,
            place,
            sizes,
            page,
            sharp,
            from,
            count,
            stores,
            renamed,
            widthless,
            over,
            dpr,
            wd,
            why,
        } = &self.offer;
        let over = if *over { ", over another page" } else { "" };
        let taken = self
            .width
            .map_or("the shown one".to_owned(), |width| width.to_string());
        let why = why.map_or(String::new(), |why| {
            format!("; the list told nothing: {why:?}")
        });
        let mut passed = String::new();
        if *stores > 0 {
            passed.push_str(&format!("; stores asked: {stores}"));
        }
        if !renamed.is_empty() {
            passed.push_str(&format!("; in other files: {}", widths(renamed)));
        }
        if *widthless > 0 {
            passed.push_str(&format!("; without a width: {widthless}"));
        }
        let text = format!(
            "widths in the list: {}; in the page data: {} ({count} files, {from:?}); original: {original}; taken: {taken}; shown: {natural} in {place} of {page}, sizes=\"{sizes}\", sharpness: {sharp} percent, told as dpr={dpr} wd={wd}{over}{why}{passed}",
            widths(listed),
            widths(data)
        );
        // A longer line would not be written, and the photo would fail for it.
        let text = text.chars().take(480).collect();
        (text, self.width.is_none_or(|width| width < *original))
    }
}
pub fn validate_media(v: &Value, profile: &str) -> Result<Media> {
    owners(v, profile)?;
    let kind = v["kind"]
        .as_str()
        .filter(|v| matches!(*v, "photo" | "video"))
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let signature = v["signature"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 65536)
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    let identity = strict_json::parse(signature.as_bytes(), 65_536)?;
    if identity["v"].as_u64() != Some(2)
        || identity["kind"] != kind
        || !signature::equivalent(signature, signature)
    {
        return Err(Error::new(Kind::Protocol));
    }
    let next = v["next"]
        .as_bool()
        .ok_or_else(|| Error::new(Kind::Protocol))?;
    if v["nextCount"].as_u64() != Some(u64::from(next)) {
        return Err(Error::new(Kind::Protocol));
    }
    let url = if kind == "photo" {
        Some(
            v["url"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| Error::new(Kind::Protocol))?
                .to_owned(),
        )
    } else {
        None
    };
    let width = match v.get("width") {
        None => None,
        Some(width) if kind == "photo" => Some(
            width
                .as_u64()
                .and_then(|width| u32::try_from(width).ok())
                .ok_or_else(|| Error::new(Kind::Protocol))?,
        )
        .filter(|width| *width > 0),
        Some(_) => return Err(Error::new(Kind::Protocol)),
    };
    let offer = match v.get("offer") {
        None => Offer::default(),
        Some(_) if kind != "photo" => return Err(Error::new(Kind::Protocol)),
        Some(offer) => {
            serde_json::from_value(offer.clone()).map_err(crate::base::error::protocol)?
        }
    };
    if [&offer.listed, &offer.data, &offer.renamed]
        .iter()
        .any(|widths| widths.len() > 32)
        || offer.sizes.len() > 120
        || offer.from.len() > 3
        || offer.dpr.len().max(offer.wd.len()) > 24
    {
        return Err(Error::new(Kind::Protocol));
    }
    let keys: &[&str] = if kind == "photo" {
        &["kind", "signature", "next", "nextCount", "owners", "url"]
    } else {
        &["kind", "signature", "next", "nextCount", "owners"]
    };
    if v.as_object().is_none_or(|object| {
        let more = ["width", "offer"]
            .iter()
            .filter(|key| object.contains_key(**key));
        object.len() - more.count() != keys.len()
            || keys.iter().any(|key| !object.contains_key(*key))
    }) {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(Media {
        kind: kind.to_owned(),
        signature: signature.to_owned(),
        next,
        url,
        width,
        offer,
    })
}

/// How long, in seconds, a post may take to show its author after its page is there. Without one it
/// is looked for in the list of the profile, which asks much more of Instagram.
const AUTHOR_ARRIVES: f64 = 4.0;

impl Browser {
    pub async fn media(&mut self, shortcode: &str, previous: Option<&str>) -> Result<Media> {
        self.observe_media(shortcode, previous, false)
            .await?
            .ok_or_else(|| Error::new(Kind::Protocol))
    }
    pub(super) async fn observe_media(
        &mut self,
        shortcode: &str,
        previous: Option<&str>,
        independent_entry: bool,
    ) -> Result<Option<Media>> {
        let trace_started = Instant::now();
        let mut early_rejection = None;
        let result = async {
            let mut deadline = ReadinessDeadline::new(self.settings.media, self.budget_pauses());
            let mut prior: Option<Media> = None;
            let mut preparation_attempted = false;
            let mut unknown_preparation = None;
            let mut trace_reason = None;
            let mut author = ReadinessDeadline::new(
                self.settings.media.min(AUTHOR_ARRIVES),
                self.budget_pauses(),
            );
            loop {
                self.status().await?;
                // Only the entry read may request guarded profile navigation.
                // Subsequent media reads use the established provenance mode.
                let observation_script = if independent_entry {
                    scripts::worklist_media(&self.settings.profile, shortcode)?
                } else {
                    scripts::media_with_association(
                        &self.settings.profile,
                        shortcode,
                        self.profile_link_shortcode() == Some(shortcode),
                        self.post_association(shortcode),
                    )?
                };
                let v = self.json(&observation_script).await?;
                // This local value belongs only to this poll; an absent or
                // malformed diagnostic cannot retain an earlier observation.
                let diagnostic = media_failure_diagnostic(&v);
                let last_reason;
                if independent_entry && matches!(v["kind"].as_str(), Some("loading" | "wrong_page"))
                {
                    validate_independent_refusal(&v)
                        .inspect_err(|_| early_rejection = Some("invalid_fields"))?;
                }
                if v["kind"] == "wrong_page" {
                    early_rejection = Some("wrong_page");
                    return Err(Error::new(Kind::Validation));
                }
                if matches!(v["kind"].as_str(), Some("photo" | "video")) {
                    let current =
                        validate_media(&v, &self.settings.profile).inspect_err(|error| {
                            early_rejection = Some(if error.kind == Kind::Validation {
                                "wrong_owner"
                            } else {
                                "invalid_fields"
                            });
                        })?;
                    let changed =
                        previous.is_none_or(|s| !signature::equivalent(s, &current.signature));
                    if changed
                        && prior.as_ref().is_some_and(|p| {
                            p.kind == current.kind
                                && p.next == current.next
                                && signature::equivalent(&p.signature, &current.signature)
                        })
                    {
                        self.pipe.trace("carousel","end","info",json!({"shortcode":shortcode,"generation":self.generation}),json!({"phase":"media_readiness","kind":current.kind,"next":current.next,"signature_equal":previous.is_some_and(|s|signature::equivalent(s,&current.signature)),"raw_signature_equal":previous.is_some_and(|s|s==current.signature),"prepared":preparation_attempted,"outcome":"accepted"}),Some(trace_started.elapsed()));
                        return Ok(Some(current));
                    }
                    last_reason = if !changed {
                        "unchanged_slide"
                    } else if prior.is_some() {
                        "unstable_media"
                    } else {
                        "awaiting_stability"
                    };
                    prior = Some(current);
                } else if v["kind"] != "loading" {
                    early_rejection = Some("invalid_fields");
                    return Err(Error::new(Kind::Protocol));
                } else {
                    if independent_entry {
                        if let Some(error) = independent_owner_rejection(&v) {
                            early_rejection = MEDIA_FAILURE_REASONS
                                .iter()
                                .copied()
                                .find(|reason| v["diagnostic"]["reason"] == *reason);
                            return Err(error);
                        }
                        if independent_owner_unavailable(&v) {
                            if let Some(error) = unknown_preparation.take() {
                                return Err(error);
                            }
                            if author_not_shown_yet(&v) && !author.expired(self.budget_pauses()) {
                                prior = None;
                                self.wait(self.settings.poll).await?;
                                continue;
                            }
                            // Always, because the reason of an earlier wait may have the same name.
                            let reason = media_loading_reason(&v);
                            self.trace_media_wait(
                                "warning",
                                shortcode,
                                reason,
                                preparation_attempted,
                                &v,
                            );
                            return Ok(None);
                        }
                    }
                    last_reason = media_loading_reason(&v);
                    if matches!(
                        last_reason,
                        "native_media_unavailable" | "carousel_control_not_visible"
                    ) && !preparation_attempted
                        && !deadline.expired(self.budget_pauses())
                    {
                        self.admit(Action::Carousel).await?;
                        // Activation is not media proof. An unknown acknowledgement
                        // permits only fresh reads, never another click in this call.
                        preparation_attempted = true;
                        prior = None;
                        let unknown = self.prepare_media(shortcode, &mut early_rejection).await?;
                        if independent_entry {
                            unknown_preparation = unknown;
                        }
                    }
                }
                if trace_reason != Some(last_reason) {
                    trace_reason = Some(last_reason);
                    self.trace_media_wait(
                        "info",
                        shortcode,
                        last_reason,
                        preparation_attempted,
                        &v,
                    );
                }
                if deadline.expired(self.budget_pauses()) {
                    self.pipe.trace("carousel","fail","warning",json!({"shortcode":shortcode,"generation":self.generation}),json!({"phase":"media_readiness","reason":last_reason,"prepared":preparation_attempted,"unknown_ack":unknown_preparation.is_some()}),Some(trace_started.elapsed()));
                    let mut message = format!(
                        "Browser failure: media_readiness; reason={last_reason}; expects_change={}.",
                        previous.is_some()
                    );
                    if let Some(diagnostic) = diagnostic {
                        message.push_str(&format!(
                            " {diagnostic}; preparation_attempted={preparation_attempted}; profile_proven={}; association_present={}.",
                            self.profile_link_shortcode() == Some(shortcode),
                            self.post_association(shortcode).is_some()
                        ));
                    }
                    let _ = self.pipe.event(&message, true).await;
                    return Err(unknown_preparation.unwrap_or_else(|| Error::new(Kind::Media)));
                }
                self.wait(self.settings.poll).await?;
            }
        };
        let outcome = result.await;
        if let Err(error) = &outcome {
            let mut facts =
                json!({"phase":"media_readiness","kind":crate::base::trace::kind(error.kind)});
            if independent_entry && let Some(reason) = early_rejection {
                facts["mode"] = json!("direct_worklist");
                facts["reason"] = json!(reason);
            }
            self.pipe.trace(
                "carousel",
                "fail",
                "warning",
                json!({"shortcode":shortcode,"generation":self.generation}),
                facts,
                Some(trace_started.elapsed()),
            );
        }
        outcome.map_err(|error: Error| error.at_local_operation(LocalOperation::MediaObservation))
    }
    /// One touch that lets the page show the photo or video. It answers the error of a touch
    /// nobody knows the outcome of.
    async fn prepare_media(
        &mut self,
        shortcode: &str,
        early_rejection: &mut Option<&'static str>,
    ) -> Result<Option<Error>> {
        let mut unknown = None;
        let preparation = self
            .act(
                Action::Carousel,
                &scripts::prepare_media_with_association(
                    &self.settings.profile,
                    shortcode,
                    self.profile_link_shortcode() == Some(shortcode),
                    self.post_association(shortcode),
                )?,
            )
            .await;
        self.pipe.trace("carousel",if preparation.is_ok(){"decision"}else{"refuse"},"info",json!({"shortcode":shortcode,"generation":self.generation}),json!({"operation":"prepare","phase":"prepare","reason":preparation.as_ref().map_or("unknown_acknowledgement",|reply|crate::base::trace::reason(reply)),"unknown_ack":preparation.as_ref().err().is_some_and(|error|error.kind==Kind::PipeTimeout),"profile_proven":self.profile_link_shortcode()==Some(shortcode),"association_present":self.post_association(shortcode).is_some()}),None);
        match preparation {
            Ok(reply) if reply == "prepared" => {
                self.pipe.event(
                    "Activated the visible post video Play control; waiting for verified media.",
                    false,
                ).await?;
            }
            Ok(reply) if reply == "revealed" => {
                self.pipe.event(
                    "Revealed the owned carousel Next control; verifying the current slide before advancing.",
                    false,
                ).await?;
            }
            Ok(reply) if reply == "photo_revealed" => {
                self.pipe.event(
                    "Revealed the current post photo vertically; waiting for fresh verified media.",
                    false,
                ).await?;
            }
            Ok(reply) if matches!(reply.as_str(), "missing" | "ambiguous" | "not_visible") => {
                let diagnostic = match reply.as_str() {
                    "missing" => PreparationDiagnostic::Missing,
                    "ambiguous" => PreparationDiagnostic::Ambiguous,
                    _ => PreparationDiagnostic::NotVisible,
                };
                let _ = self.pipe.event(diagnostic.message(), true).await;
            }
            Ok(reply) if matches!(reply.as_str(), "wrong_page" | "wrong_owner") => {
                *early_rejection = Some(if reply == "wrong_page" {
                    "wrong_page"
                } else {
                    "wrong_owner"
                });
                return Err(Error::new(Kind::Validation));
            }
            Ok(_) => return Err(Error::new(Kind::Protocol)),
            Err(error) if error.kind == Kind::PipeTimeout => {
                unknown = Some(error);
                let _ = self
                    .pipe
                    .event(
                        PreparationDiagnostic::UnknownAcknowledgement.message(),
                        true,
                    )
                    .await;
            }
            Err(error) => return Err(error),
        }
        Ok(unknown)
    }
    fn trace_media_wait(
        &self,
        level: &str,
        shortcode: &str,
        reason: &'static str,
        prepared: bool,
        v: &Value,
    ) {
        let mut facts = json!({"phase":"media_readiness","reason":reason,"prepared":prepared,"profile_proven":self.profile_link_shortcode()==Some(shortcode),"association_present":self.post_association(shortcode).is_some()});
        for (source, target) in [
            ("scrollY", "scroll_y"),
            ("viewportHeight", "viewport_height"),
            ("mediaCount", "media_count"),
        ] {
            if let Some(n) = v["diagnostic"][source]
                .as_f64()
                .filter(|n| n.is_finite() && *n >= 0.0 && *n <= 1_000_000_000.0)
            {
                facts[target] = json!(n.round() as u64);
            }
        }
        self.pipe.trace(
            "carousel",
            "observe",
            level,
            json!({"shortcode":shortcode,"generation":self.generation}),
            facts,
            None,
        );
        let shape = v["diagnostic"]["shape"].as_array().into_iter().flatten();
        for reason in std::iter::once(&v["diagnostic"]["reason"])
            .chain(shape)
            .filter_map(Value::as_str)
        {
            self.pipe.trace(
                "carousel",
                "observe",
                level,
                json!({"shortcode":shortcode,"generation":self.generation}),
                json!({"phase":"media_readiness","reason":crate::base::trace::reason(reason)}),
                None,
            );
        }
    }
    pub async fn next(&mut self, shortcode: &str, signature: &str) -> Result<String> {
        let result = async {
            self.action_pause(Action::Carousel).await?;
            self.status().await?;
            let result = self
                .act(
                    Action::Carousel,
                    &scripts::next_with_association(
                        &self.settings.profile,
                        shortcode,
                        signature,
                        self.profile_link_shortcode() == Some(shortcode),
                        self.post_association(shortcode),
                    )?,
                )
                .await?;
            if !matches!(
                result.as_str(),
                "clicked"
                    | "already_changed"
                    | "missing"
                    | "ambiguous"
                    | "wrong_page"
                    | "wrong_owner"
            ) {
                return Err(Error::new(Kind::Protocol));
            }
            Ok(result)
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::MediaObservation))
    }
}
