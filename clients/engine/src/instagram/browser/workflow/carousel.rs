//! The slides of one post, one after the other.
use super::*;

impl Work<'_> {
    pub(super) async fn carousel(
        &self,
        browser: &mut Browser,
        (shortcode, published): (&str, &str),
        resume: &PostResumeResponse,
        looks: &mut Looks,
        taken: &mut Taken,
    ) -> Result<End> {
        let mut previous: Option<String> = None;
        let mut pending: Option<Media> = None;
        // Every invocation, including initial entry, begins only after the
        // canonical fresh-page barrier; a profile-link SPA route is insufficient.
        let mut observed = Vec::new();
        let mut slides = self.told(Slides::new(resume, looks)).await?;
        for index in 1..=self.settings.max_slides {
            self.pipe.trace_post(shortcode, Some(index as u64));
            self.lease
                .progress(json!({"phase":"carousel_ingest","slide":index}))
                .await?;
            let from_lookahead = pending.is_some();
            let item = match pending.take() {
                Some(pending) => pending,
                None => {
                    self.look(
                        browser,
                        shortcode,
                        previous.as_deref(),
                        "carousel_current_media",
                    )
                    .await?
                }
            };
            // The page of a known slide without a next one is read once more: its button can be
            // late.
            let ends_early = !item.next && slides.wants_more_after(&item);
            let item = if from_lookahead || ends_early {
                revalidate_slide(browser, shortcode, &item, ends_early).await?
            } else {
                item
            };
            self.pipe.trace("carousel","observe","info",json!({}),json!({"phase":"media_readiness","kind":item.kind,"next":item.next,"first_slide":index==1,"final_slide":!item.next,"observed_slides":observed.len(),"signature_equal":previous.as_deref().is_some_and(|prior|super::super::signature::equivalent(prior,&item.signature)),"raw_signature_equal":previous.as_deref().is_some_and(|prior|prior==item.signature)}),None);
            if item.next && index == self.settings.max_slides {
                return self.told(Err(slides.too_many(index))).await;
            }
            let place = slides.place(&item);
            if item.next {
                self.advance(browser, shortcode, &item, index).await?;
                previous = Some(item.signature.clone());
                pending = Some(
                    self.look(
                        browser,
                        shortcode,
                        previous.as_deref(),
                        "carousel_lookahead_media",
                    )
                    .await?,
                );
            } else {
                match self.told(slides.end(looks)).await? {
                    End::Whole => {}
                    again => return Ok(again),
                }
            }
            let (number, kept) = self.record_of(place, index).await?;
            if let Some(number) = number {
                let stable_key = stable_key(shortcode, number);
                if kept {
                    self.reuse(index, &stable_key, taken).await?;
                } else {
                    let shot = Shot {
                        shortcode,
                        published,
                        index,
                        number,
                        stable_key: &stable_key,
                        item: &item,
                        // Only the last record of a post of which every record was seen ends it.
                        all: slides
                            .all_seen()
                            .filter(|count| !item.next && *count == number),
                    };
                    self.take(browser, &shot, taken).await?;
                }
                observed.push(ObservedSlide {
                    slide_index: number,
                    stable_key,
                    kind: kind_of(&item),
                });
            }
            if !item.next {
                // Analysis/upload may have taken time. Every path, including
                // accepted-only reuse and video, proves the same final no-Next
                // observation immediately before declaring current-job closure.
                revalidate(browser, shortcode, &item).await?;
                observed.sort_by_key(|slide| slide.slide_index);
                let absent = slides.absent();
                self.tell_absent(&absent).await?;
                self.seal(shortcode, resume.post_id, &observed, &absent)
                    .await?;
                return Ok(End::Whole);
            }
        }
        Err(Error::new(Kind::Media))
    }

    /// An error of the slides goes to the log before it ends the post.
    async fn told<T>(&self, result: Result<T>) -> Result<T> {
        if let Err(error) = &result {
            self.pipe.event(&error.diagnostic(), true).await?;
        }
        result
    }

    async fn look(
        &self,
        browser: &mut Browser,
        shortcode: &str,
        previous: Option<&str>,
        reason: &'static str,
    ) -> Result<Media> {
        match browser.media(shortcode, previous).await {
            Ok(item) => Ok(item),
            Err(error) => Err(self
                .page_failed(error, reason, json!({"phase":"carousel_ingest"}))
                .await),
        }
    }

    async fn page_failed(&self, error: Error, reason: &'static str, mut facts: Value) -> Error {
        if !error.kind.is_before_the_page() {
            facts["reason"] = json!(reason);
            facts["kind"] = json!(crate::base::trace::kind(error.kind));
            self.pipe
                .trace("carousel", "fail", "warning", json!({}), facts, None);
            let _ = self
                .pipe
                .event(&format!("Post browser failure: {reason}."), true)
                .await;
        }
        error
    }

    /// To the next slide of the page.
    async fn advance(
        &self,
        browser: &mut Browser,
        shortcode: &str,
        item: &Media,
        index: usize,
    ) -> Result<()> {
        browser.dwell(self.settings.carousel_delay).await?;
        self.pipe.trace(
            "carousel",
            "begin",
            "info",
            json!({}),
            json!({"operation":"next","phase":"advance"}),
            None,
        );
        let result = match browser.next(shortcode, &item.signature).await {
            Ok(result) => result,
            Err(error) => {
                let facts = json!({"operation":"next","phase":"advance"});
                return Err(self
                    .page_failed(error, "carousel_next_request", facts)
                    .await);
            }
        };
        self.pipe.trace(
            "carousel",
            "end",
            "info",
            json!({}),
            json!({"operation":"next","phase":"advanced","reason":crate::base::trace::reason(&result)}),
            None,
        );
        let (reason, kind) = match result.as_str() {
            "clicked" => return Ok(()),
            "already_changed" => ("already_changed", Kind::Media),
            "missing" => ("missing", Kind::Media),
            "ambiguous" => ("ambiguous", Kind::Media),
            "wrong_page" => ("wrong_page", Kind::Validation),
            "wrong_owner" => ("wrong_owner", Kind::Validation),
            _ => ("unclassified", Kind::Media),
        };
        let _ = self
            .pipe
            .event(
                &format!("Post browser failure: carousel_next; reason={reason}; slide={index}."),
                true,
            )
            .await;
        Err(Error::new(kind).at_local_operation(LocalOperation::MediaObservation))
    }

    /// The record a slide of the page is, if it is one, and whether the server has its photo.
    async fn record_of(&self, place: Place, index: usize) -> Result<(Option<i64>, bool)> {
        let (number, kept) = match place {
            Place::Kept(number) => (Some(number), true),
            Place::Wanted(number) | Place::New(number) => (Some(number), false),
            Place::Wider(number, taken) => {
                self.pipe
                    .event(
                        &format!(
                            "Slide {index}: it was taken {taken} wide and is taken again wider."
                        ),
                        false,
                    )
                    .await?;
                (Some(number), false)
            }
            Place::Repeated => {
                self.pipe
                    .event(
                        &format!("Slide {index}: the page showed this photo before."),
                        true,
                    )
                    .await?;
                (None, true)
            }
            Place::Unsure => (None, true),
        };
        if let Some(number) = number.filter(|number| *number != index as i64) {
            self.pipe
                .event(&format!("Slide {index}: it is record {number}."), false)
                .await?;
        }
        Ok((number, kept))
    }

    async fn reuse(&self, index: usize, stable_key: &str, taken: &mut Taken) -> Result<()> {
        self.pipe.trace(
            "carousel",
            "decision",
            "info",
            json!({}),
            json!({"phase":"reuse","outcome":"reused"}),
            None,
        );
        taken.had(stable_key);
        self.pipe
            .news(
                News::PhotoKnown,
                Some(index as u64),
                &format!("Slide {index}: server resume accepted; transfer skipped."),
                false,
            )
            .await
    }

    async fn tell_absent(&self, absent: &[i64]) -> Result<()> {
        if absent.is_empty() {
            return Ok(());
        }
        let gone: Vec<_> = absent.iter().map(i64::to_string).collect();
        self.pipe
            .event(
                &format!(
                    "The post does not have the slides of records {} any more. Their photos are kept.",
                    gone.join(", ")
                ),
                false,
            )
            .await
    }
}
