//! Going from the list to a post through its own link, as a person does.
use super::*;

mod search;
use search::Step;

pub(super) enum PreparationDiagnostic {
    Missing,
    Ambiguous,
    NotVisible,
    UnknownAcknowledgement,
}
impl PreparationDiagnostic {
    pub(super) fn message(self) -> &'static str {
        match self {
            Self::Missing => {
                "Browser preparation outcome: missing; continuing fresh reads without another activation."
            }
            Self::Ambiguous => {
                "Browser preparation outcome: ambiguous; continuing fresh reads without another activation."
            }
            Self::NotVisible => {
                "Browser preparation outcome: not_visible; continuing fresh reads without another activation."
            }
            Self::UnknownAcknowledgement => {
                "Browser preparation outcome: unknown_acknowledgement; reconciling by fresh reads without another activation."
            }
        }
    }
}

impl Browser {
    /// The post on the page was looked for in the list, as its address alone does not prove whose
    /// it is.
    pub(crate) fn needed_the_list(&self, shortcode: &str) -> bool {
        self.profile_link_shortcode() == Some(shortcode)
    }
    pub(super) async fn open_worklist_profile_link(
        &mut self,
        shortcode: &str,
        allow_skip: bool,
    ) -> Result<()> {
        match self
            .open_profile_link(shortcode, false, Some(allow_skip))
            .await
        {
            Err(error) if error.is_grid_route_refusal() => {}
            result => return result,
        }
        self.cancellation.check()?;
        self.pipe.event(
            "The profile grid refused the current page. Reopening the exact profile once before retrying this post.",
            true,
        ).await?;
        self.status().await?;
        self.navigate(&address::profile(&self.settings.profile))
            .await?;
        self.open_profile_link(shortcode, false, Some(allow_skip))
            .await
    }
    pub(super) async fn open_profile_link(
        &mut self,
        shortcode: &str,
        require_profile_route: bool,
        worklist_absence_skip: Option<bool>,
    ) -> Result<()> {
        self.find_and_open_link(shortcode, require_profile_route, worklist_absence_skip)
            .await
            .map_err(|error| error.at_local_operation(LocalOperation::PostNavigation))
    }
    async fn find_and_open_link(
        &mut self,
        shortcode: &str,
        require_profile_route: bool,
        worklist_absence_skip: Option<bool>,
    ) -> Result<()> {
        scripts::anchor(&self.settings.profile, shortcode, false)?;
        let previous = self.profile_link_shortcode().map(str::to_owned);
        self.provenance = None;
        self.pipe
            .progress(crate::app::progress::Update::Phase(
                crate::app::progress::Phase::Posts,
            ))
            .await?;
        let profile_url = address::profile(&self.settings.profile);
        let status = self.status().await?;
        let mut return_failure = None;
        if status_route(&status).as_deref() != Some(&profile_url) {
            if require_profile_route {
                self.trace_publication(shortcode, "refuse", "wrong_page", "rejected");
                return Err(Error::new(Kind::Validation));
            }
            return_failure = self
                .back_to_the_list(previous.as_deref(), &profile_url)
                .await?;
        }
        let grid = if require_profile_route {
            self.grid().await?
        } else {
            self.reacquire_profile_grid(return_failure).await?
        };
        let mut search = self
            .start_search(shortcode, &profile_url, require_profile_route, grid)
            .await?;
        loop {
            match self.search_step(&mut search).await {
                Ok(Step::Again) => {}
                Ok(Step::Opened) => {
                    return self
                        .pipe
                        .news(
                            News::PostOpened,
                            None,
                            "Opened the next eligible post through its profile link.",
                            false,
                        )
                        .await;
                }
                Ok(Step::Ended) => break,
                Err(error)
                    if error.is_list_limit()
                        && search.took_too_much(self.settings.action_pacing.factor()) =>
                {
                    break;
                }
                Err(error) => return Err(error),
            }
        }
        self.tell_search_failure(&search).await;
        self.skip_a_missing_link(&search, worklist_absence_skip)
            .await?;
        Err(Error::new(Kind::Navigation))
    }

    /// Leaves the open post for the list it came from. An error it answers is of a list that did
    /// not get ready: the list has to be read anew.
    async fn back_to_the_list(
        &mut self,
        previous: Option<&str>,
        profile_url: &str,
    ) -> Result<Option<Error>> {
        let Some(previous) = previous else {
            self.navigate(profile_url).await?;
            return Ok(None);
        };
        self.pipe
            .event("Returning from the open post to its profile grid.", false)
            .await?;
        self.action_pause(Action::Profile).await?;
        let returned = self
            .act(
                Action::Profile,
                &scripts::history(&self.settings.profile, previous)?,
            )
            .await;
        match returned {
            Ok(value) if value == "back_started" => match self.ready(profile_url).await {
                Ok(()) => {}
                Err(error) if matches!(error.kind, Kind::Navigation | Kind::EmptyDocument) => {
                    self.pipe
                        .event(
                            "Acknowledged profile return is not ready; reacquiring its grid.",
                            true,
                        )
                        .await?;
                    return Ok(Some(error));
                }
                Err(error) => return Err(error),
            },
            Err(error) if error.kind == Kind::PipeTimeout => {
                self.reconcile_navigation(profile_url, error).await?;
            }
            Ok(value) if matches!(value.as_str(), "wrong_page" | "unavailable") => {
                self.tell_refusal("history_return", &value).await;
                self.navigate(profile_url).await?;
            }
            Ok(_) => {
                self.tell_refusal("history_return", "unclassified_reply")
                    .await;
                return Err(Error::new(Kind::Protocol));
            }
            Err(error) => return Err(error),
        }
        Ok(None)
    }

    async fn tell_refusal(&self, what: &str, reason: &str) {
        let _ = self
            .pipe
            .event(&format!("Browser refusal: {what}; reason={reason}."), true)
            .await;
    }
}
