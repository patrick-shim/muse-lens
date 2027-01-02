//! What the server says beside a refusal: why it refused, and what the app does then. It knows
//! more than its general codes tell, so it goes before what the app would guess from them. A
//! server of before says nothing here, and then the guess stands.
use super::*;

/// Work on one post or one of its photos.
const OF_A_PHOTO: [&str; 4] = [
    "asset.preflight",
    "asset.analysis",
    "upload.initialize",
    "upload.content",
];
const OF_A_POST: [&str; 5] = [
    "post.inspect",
    "post.resume",
    "post.seal",
    "post.defer",
    "post.skip",
];

impl Error {
    /// `reason` and `answer` are the words of the server. A reason of tomorrow is not known here,
    /// but its answer is.
    pub(crate) fn refused(
        status: u16,
        code: String,
        reason: Option<&str>,
        answer: Option<&str>,
    ) -> Self {
        let Some(answer) = answer.and_then(Answer::of) else {
            return Self::http(status, code);
        };
        let mut error = Self::classified(status, code);
        error.reason = reason.and_then(Refusal::of);
        error.answer = Some(answer);
        error.kind = match (answer, error.kind) {
            // It is only too early.
            (Answer::AskAgain, Kind::Conflict | Kind::Validation | Kind::Protocol) => Kind::Service,
            (Answer::Stop, _) => Kind::Cancelled,
            (_, kind) => kind,
        };
        error
    }
    pub(crate) fn answer(&self) -> Option<Answer> {
        self.answer
    }
    fn is_of(&self, operations: &[&str]) -> bool {
        self.operation
            .is_some_and(|operation| operations.contains(&operation))
    }
    /// The server was asked for a job or about one. Whether we are online, how fast we may go and
    /// which versions there are has nothing to do with it.
    pub(crate) fn is_of_kept_work(&self) -> bool {
        self.operation
            .and_then(|operation| operation.split_once('.'))
            .is_some_and(|(of, _)| matches!(of, "job" | "post" | "asset" | "upload"))
    }
    /// Whether the server wants just this left out, or nothing if it does not say.
    fn leaves_out(&self) -> Option<bool> {
        let answer = self.answer?;
        // A photo that is too large for the server says nothing about the others.
        let large = self.reason == Some(Refusal::RequestTooLarge) && self.is_of(&OF_A_PHOTO);
        Some(answer == Answer::LeaveOut || large)
    }
    /// The server tried to store this photo until its tries came to an end. Another run tries anew.
    pub(crate) fn photo_given_up() -> Self {
        let mut error = Self::new(Kind::Conflict).at_operation("asset.analysis");
        error.answer = Some(Answer::LeaveOut);
        error
    }
    /// The server set this photo aside. No run of this job brings it any more, but a later job may.
    pub(crate) fn photo_set_aside() -> Self {
        let mut error = Self::photo_given_up();
        error.reason = Some(Refusal::PhotoSetAside);
        error
    }
    pub(crate) fn is_photo_set_aside(&self) -> bool {
        self.reason == Some(Refusal::PhotoSetAside) && self.is_refused_photo()
    }
    /// The server refused one photo, and nothing says that it would refuse the next.
    pub(crate) fn is_refused_photo(&self) -> bool {
        self.is_of(&OF_A_PHOTO) && self.leaves_out().unwrap_or(self.kind == Kind::Conflict)
    }
    /// The server refused what was said of one post. The others are not to blame.
    pub(crate) fn is_refused_post(&self) -> bool {
        let guess = self.is_of(&["post.inspect", "post.resume"])
            && matches!(
                self.kind,
                Kind::Protocol | Kind::Conflict | Kind::Validation
            );
        self.is_of(&OF_A_POST) && self.leaves_out().unwrap_or(guess)
    }
    /// The server refused a post or a photo of it, so no page was at fault.
    pub(crate) fn is_refusal(&self) -> bool {
        self.is_refused_post() || self.is_refused_photo()
    }
    /// The server refused every post of the row that ended the run.
    pub(crate) fn is_ceiling_of_refusals(&self) -> bool {
        self.kind == Kind::PostFailureCeiling && self.operation.is_some() && !self.is_unread()
    }
    /// The server says that a photo or a post is still missing, though this run saw to all of them.
    /// The next run asks for every post again and finds what is left.
    pub(crate) fn is_refused_end(&self) -> bool {
        self.kind == Kind::Conflict
            && matches!(self.operation, Some("job.browser_seal" | "post.seal"))
            && self.answer.is_none_or(|answer| answer == Answer::LookAgain)
    }
    /// Something came that is no answer at all.
    pub(crate) fn no_answer(self) -> Self {
        self.with_misfit(Misfit {
            place: "answer:unread".to_owned(),
            of_answer: true,
        })
    }
    fn with_misfit(mut self, misfit: Misfit) -> Self {
        self.misfit = Some(Box::new(misfit));
        self
    }
    /// The field that broke the contract, of an answer or of what this app wanted to ask.
    pub fn misfit(&self) -> Option<&str> {
        self.misfit.as_ref().map(|misfit| misfit.place.as_str())
    }
    /// The server answered, and this app could not read it. Neither a page nor another computer
    /// has anything to do with it.
    pub(crate) fn is_unread(&self) -> bool {
        self.misfit.as_ref().is_some_and(|misfit| misfit.of_answer)
    }
    /// This end came of an answer that could not be read, or of a refusal, so it is told as that.
    pub(crate) fn because_of(mut self, cause: &Self) -> Self {
        if cause.is_unread() || cause.is_refusal() {
            self.misfit.clone_from(&cause.misfit);
            self.operation = cause.operation;
            self.request = cause.request.clone();
        }
        self
    }
    /// The server or its answer did not fit to what the app holds. No page was at fault.
    pub(crate) fn is_disagreement(&self) -> bool {
        matches!(
            self.kind,
            Kind::Protocol | Kind::Conflict | Kind::Validation
        ) && (self.operation.is_some() || self.status.is_some() || self.is_unread())
            && self.claim_readiness().is_none()
            && !self.is_grid_route_refusal()
            && !matches!(
                self.answer,
                Some(Answer::UpdateApp | Answer::NeedsOwner | Answer::Stop)
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(refusal: Refusal, status: u16, operation: &str) -> Error {
        Error::refused(
            status,
            refusal.code().into(),
            Some(refusal.as_str()),
            Some(refusal.answer().as_str()),
        )
        .at_operation(operation)
    }
    #[test]
    fn an_answer_says_what_a_general_code_does_not() {
        let post = of(Refusal::PostClosed, 409, "post.seal");
        assert!(post.is_refused_post() && !post.is_refused_end());
        let end = of(Refusal::PostsUnfinished, 409, "job.browser_seal");
        assert!(end.is_refused_end() && end.is_disagreement());
        assert!(of(Refusal::PhotoUnknown, 404, "asset.analysis").is_refused_photo());
        assert!(of(Refusal::RequestTooLarge, 413, "upload.content").is_refused_photo());
        assert!(!of(Refusal::RecordBroken, 409, "asset.preflight").is_refused_photo());
        let early = of(Refusal::JobInUse, 409, "job.heartbeat");
        assert_eq!(early.kind, Kind::Service);
    }
    #[test]
    fn a_reason_of_tomorrow_is_answered_as_the_server_says() {
        let told = |answer| {
            Error::refused(409, "of_tomorrow".into(), Some("unheard_of"), Some(answer))
                .at_operation("post.inspect")
        };
        let leave = told("leave_out");
        assert!(leave.is_refused_post() && leave.definite());
        assert_eq!(leave.reason, None);
        assert_eq!(told("ask_again").kind, Kind::Service);
        assert_eq!(told("stop").kind, Kind::Cancelled);
        assert!(!told("needs_owner").is_disagreement());
        // An answer that is not known either is as none.
        assert_eq!(told("of_tomorrow_too").answer(), None);
        assert!(!told("of_tomorrow_too").definite());
    }
    #[test]
    fn whatever_the_server_says_only_people_are_waited_for_who_can_help() {
        use muselens_core::base::situations::Situation;
        for refusal in Refusal::ALL {
            let error = of(*refusal, 409, "job.claim");
            let told = error.situation();
            match refusal.answer() {
                Answer::UpdateApp => assert_eq!(told, Situation::UpdateRequired, "{refusal:?}"),
                // A refusal is always known, and never "for an unknown reason".
                _ => assert_ne!(told, Situation::Problem, "{refusal:?}"),
            }
        }
    }
}
