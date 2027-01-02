//! One pass over the photos without a caption. Every photo that is taken gets an answer, one
//! photo never keeps the next from its turn, and nothing is tried without end. The transport,
//! the person check and the computers are traits, so the rules are the same everywhere.
use super::*;
use desk::{Desk, HANDOVER, Taken};
use history::{GivenUp, History, Took};
use judge::Judge;
use muselens_caption_engine::{
    Watch,
    ladder::{self, Next},
};
use muselens_core::{captions::training::Outcome, contracts::captions::CaptionEnd};
use report::Report;

/// So many failures of a computer in a row that say nothing about the photos.
const FAILURES: u32 = 3;
const HOSTED: usize = 3;

pub(crate) struct Computer {
    pub slot: usize,
    pub provider: Provider,
    pub wire: String,
    pub origin: String,
    pub model: String,
    pub digest: String,
    pub account: String,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Chosen {
    Computer(usize),
    /// None of the wanted ones answers, but another one is there.
    Others,
    Nobody,
}
pub(crate) trait Writers {
    /// The computers that a photo may go to.
    fn permitted(&self) -> Vec<Computer>;
    /// The owner changed the settings.
    fn changed(&self) -> bool;
    /// The first of the wanted ones that answers. The hosted one comes last.
    async fn choose(&mut self, wanted: &[usize]) -> Chosen;
    /// What was found out about the computers, for the screen.
    fn reasons(&self) -> &[String];
    async fn write(
        &mut self,
        slot: usize,
        bytes: &[u8],
        recipe: Recipe,
        watch: Watch<'_>,
    ) -> std::result::Result<(String, Option<u64>), Failure>;
    fn completed(&mut self, slot: usize, ms: u64);
    fn failed(&mut self, slot: usize);
}

pub(crate) struct Pass<'a, 'r, D, J, W> {
    pub desk: D,
    pub judge: &'a J,
    pub writers: &'a mut W,
    pub history: &'a History,
    pub told: &'a mut Report<'r>,
    /// Seconds.
    pub clock: &'a dyn Fn() -> i64,
    /// Something newer waits.
    pub stop: &'a dyn Fn() -> bool,
    pub limit: usize,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Done {
    pub processed: usize,
    pub saved: usize,
}

impl<D: Desk, J: Judge, W: Writers> Pass<'_, '_, D, J, W> {
    pub async fn run(mut self) -> Result<Done> {
        let pass = (self.clock)();
        let mut done = Done::default();
        let mut failures = 0;
        self.told.given_up(self.history)?;
        while done.processed < self.limit && !(self.stop)() {
            let Some(offer) = self.desk.offer().await? else {
                self.history.end_pass(pass)?;
                self.told.given_up(self.history)?;
                break;
            };
            let id = offer.id;
            self.history.met(id, pass, offer.captioned)?;
            // Whoever asks for a caption wants every computer to try again.
            if let Some(request) = offer.request
                && self.history.is_new(id, request)?
            {
                self.history.forget(Some(&[id]))?;
            }
            let now = (self.clock)();
            let waits = self.history.photo_waits(id, now)?;
            if let Some((reason, true)) = &waits {
                self.give_up(id, None, Some(reason), String::new(), pass)?;
            }
            if waits.is_some() || self.history.unanswered(id, now)? {
                continue;
            }
            if self.writers.changed() {
                break;
            }
            let computers = self.writers.permitted();
            let steps = self.steps(&computers, id)?;
            let waits = steps.contains(&Next::Later);
            // A photo leaves the house only when the own computers are through with it.
            let wanted: Vec<usize> = computers
                .iter()
                .zip(&steps)
                .filter(|(c, step)| matches!(step, Next::Write(_)) && !(waits && c.slot == HOSTED))
                .map(|(c, _)| c.slot)
                .collect();
            if wanted.is_empty() && !computers.is_empty() {
                if !waits {
                    self.give_up(id, None, None, String::new(), pass)?;
                }
                continue;
            }
            let slot = match self.writers.choose(&wanted).await {
                Chosen::Computer(slot) => slot,
                // It goes on when the other computer is there again.
                Chosen::Others => {
                    if !waits {
                        self.give_up(id, None, None, String::new(), pass)?;
                    }
                    continue;
                }
                Chosen::Nobody => {
                    if let Some(first) = computers.first() {
                        self.state(first, "unavailable", "")?;
                    }
                    let reasons = self.writers.reasons().join(", ");
                    return Err(format!("no computer: {reasons}").into());
                }
            };
            let Some((c, Next::Write(recipe))) =
                computers.iter().zip(steps).find(|(c, _)| c.slot == slot)
            else {
                return Err("slot".into());
            };
            if self.writers.changed() {
                break;
            }
            let start = Instant::now();
            let photo = match self.desk.take(recipe, &c.wire, &c.model).await {
                Ok(Taken::Photo(photo)) => photo,
                Ok(Taken::Busy) => continue,
                // The next pass begins with the others.
                Err(error) => {
                    self.photo_failed(id, None, "not_fetched", pass)?;
                    return Err(error);
                }
                Ok(Taken::Unavailable) => {
                    self.photo_failed(id, None, "unavailable", pass)?;
                    continue;
                }
            };
            done.processed += 1;
            let sha256 = &photo.identity.sha256;
            if !photo.checked && !self.shows_a_person(c, id, &photo, pass).await? {
                continue;
            }
            // The claim has to outlast the answer of the model.
            if photo.claimed.elapsed() > HANDOVER {
                self.refuse(c, "late").await?;
                self.photo_failed(id, Some(sha256), "late", pass)?;
                continue;
            }
            self.history.photo_works(id)?;
            if self.writers.changed() {
                self.refuse(c, "settings_changed").await?;
                break;
            }
            self.state(c, "processing", "")?;
            self.history.asks(&c.digest, recipe, id, (self.clock)())?;
            self.told.begin(sha256, slot);
            let sent = Instant::now();
            let told = &mut *self.told;
            let result = self
                .writers
                .write(slot, &photo.bytes, recipe, &mut |text: &str| {
                    told.text(text);
                })
                .await;
            let ms = u64::try_from(sent.elapsed().as_millis())?;
            let reason = match result {
                Ok((body, model_ms)) => {
                    self.history
                        .came_to(&c.digest, recipe, id, "unconfirmed", (self.clock)())?;
                    self.history.sends(id)?;
                    let clip_tokens = muselens_core::captions::clip::tokens(&body);
                    let words = body.split_whitespace().count();
                    let outcome = Outcome::Caption(body);
                    let ended = self.finish(c, &outcome).await?;
                    self.history.answered(id)?;
                    if ended == CaptionEnd::Saved {
                        let took = Took {
                            whole_ms: i64::try_from(start.elapsed().as_millis())?,
                            model_ms,
                            clip_tokens,
                        };
                        let now = (self.clock)();
                        self.history.saved(&c.digest, recipe, id, took, now)?;
                        self.history.measured(&route(c), ms, now)?;
                        self.told.end(sha256, slot, &outcome.line(), ms, "");
                        self.state(c, "saved", "")?;
                        self.writers.completed(slot, model_ms.unwrap_or(ms));
                        done.saved += 1;
                        failures = 0;
                        self.told.log(
                            "INFO",
                            json!({"code":"caption_written","photo":id,"computer":slot + 1,
                            "model":c.model,"elapsed_ms":ms}),
                        );
                        println!(
                            "confirmed={} words={words} clip_tokens={clip_tokens}",
                            done.saved
                        );
                        continue;
                    }
                    "unconfirmed"
                }
                Err(failure) => {
                    let reason = match failure {
                        Failure::InvalidCaption(reason) => reason,
                        Failure::Incompatible => "incompatible",
                        Failure::NotSent | Failure::NotAuthorized => "not_sent",
                        _ => "model",
                    };
                    self.history
                        .came_to(&c.digest, recipe, id, reason, (self.clock)())?;
                    self.refuse(c, reason).await?;
                    reason
                }
            };
            let text = self.told.end(sha256, slot, "", ms, reason);
            self.state(c, "deferred", reason)?;
            self.told.log(
                "INFO",
                json!({"code":"caption_refused","photo":id,"computer":slot + 1,
                "model":c.model,"reason":reason,"message":report::why(reason)}),
            );
            println!("deferred={reason}");
            if self
                .steps(&self.writers.permitted(), id)?
                .iter()
                .all(|step| step.is_over())
            {
                self.give_up(id, Some(sha256.clone()), Some(reason), text, pass)?;
            }
            // What is wrong with a text is about the photo, not about the computer.
            if reason.starts_with("format") {
                failures = 0;
                continue;
            }
            failures += 1;
            if matches!(reason, "model" | "not_sent") || slot == HOSTED || failures >= FAILURES {
                self.writers.failed(slot);
            }
        }
        Ok(done)
    }

    /// Whether the photo gets a caption. If not, the server and the history know why.
    async fn shows_a_person(
        &mut self,
        c: &Computer,
        id: i64,
        photo: &desk::Photo,
        pass: i64,
    ) -> Result<bool> {
        let sha256 = &photo.identity.sha256;
        match self.judge.judge(&photo.bytes, &photo.identity).await {
            Ok(verdict) if verdict.person => return Ok(true),
            Ok(verdict) => {
                let outcome = Outcome::NoPerson {
                    policy_sha256: self.judge.policy().to_owned(),
                    confidence: verdict.confidence,
                };
                let noted = self.finish(c, &outcome).await? == CaptionEnd::Noted;
                self.history.not_given_up(id)?;
                self.told.end(sha256, c.slot, "", 0, "no_human");
                self.told.log(
                    "INFO",
                    json!({"code":"no_person","photo":id,"known_to_server":noted,
                    "message":"Nobody is in the photo. It gets no caption and stays where it is."}),
                );
            }
            Err(error) => {
                self.refuse(c, "analysis_error").await?;
                self.told.log(
                    "WARN",
                    json!({"code":"person_check_failed","photo":id,
                    "message":"The person check failed.","error":error.to_string()}),
                );
                self.photo_failed(id, Some(sha256), "analysis_error", pass)?;
                self.state(c, "deferred", "analysis_error")?;
            }
        }
        Ok(false)
    }

    fn steps(&self, computers: &[Computer], id: i64) -> Result<Vec<Next>> {
        let now = (self.clock)();
        computers
            .iter()
            .map(|c| {
                let mut past = Vec::new();
                for recipe in [Recipe::Original, Recipe::Compact, Recipe::Pair] {
                    past.push((recipe, self.history.past(&c.digest, recipe, id)?));
                }
                let known = |recipe| {
                    past.iter()
                        .find(|(r, _)| *r == recipe)
                        .and_then(|(_, p)| *p)
                };
                Ok(ladder::next(c.provider, known, now))
            })
            .collect()
    }
    /// The answer for the claim. Without a reply nobody knows whether it arrived.
    async fn finish(&mut self, c: &Computer, outcome: &Outcome) -> Result<CaptionEnd> {
        match self.desk.finish(outcome).await {
            Ok(ended) => Ok(ended),
            Err(error) => {
                self.state(c, "review", "")?;
                Err(error)
            }
        }
    }
    async fn refuse(&mut self, c: &Computer, reason: &str) -> Result<()> {
        let reason = reason.to_owned();
        self.finish(c, &Outcome::Refused { reason }).await?;
        Ok(())
    }
    /// It is about the photo and no computer. The owner sees it once it has to rest.
    fn photo_failed(
        &mut self,
        id: i64,
        sha256: Option<&String>,
        reason: &str,
        pass: i64,
    ) -> Result<()> {
        if self.history.photo_failed(id, reason, (self.clock)())? {
            self.give_up(id, sha256.cloned(), Some(reason), String::new(), pass)?;
        }
        Ok(())
    }
    /// The owner sees it with its reason. Without one it is the last that is known.
    fn give_up(
        &mut self,
        id: i64,
        sha256: Option<String>,
        reason: Option<&str>,
        text: String,
        pass: i64,
    ) -> Result<()> {
        let reason = match reason {
            Some(reason) => reason.to_owned(),
            None => self
                .history
                .last_reason(id)?
                .unwrap_or_else(|| "model".into()),
        };
        let photo = GivenUp {
            id,
            sha256,
            reason,
            text,
            at: (self.clock)(),
        };
        if self.history.give_up(&photo, pass)? {
            self.told.log(
                "WARN",
                json!({"code":"caption_given_up","photo":id,"reason":photo.reason,
                "message":"No computer here can write a caption for this photo for now."}),
            );
            self.told.given_up(self.history)?;
        }
        Ok(())
    }
    fn state(&self, c: &Computer, state: &str, code: &str) -> Result<()> {
        let route = route(c);
        let speed = self.history.speed(&route)?;
        let state = json!({"provider":c.wire,"origin":c.origin,"model":c.model,"digest":c.digest,
            "at":(self.clock)(),"state":state,"slot":c.slot + 1,"route":route,
            "reason":report::reason(self.writers.reasons(), code)});
        self.told.state(&state, speed)
    }
}
fn route(c: &Computer) -> String {
    format!("{}/{}", c.account, c.digest)
}

#[cfg(test)]
#[path = "pass_tests.rs"]
mod tests;
