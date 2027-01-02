//! Where the photos without a caption are, and where the captions go. The rules in `pass` know
//! only the trait.
use super::*;
use muselens_client_engine::captions::caption_server::{CaptionServer, Refusal};
use muselens_core::{
    captions::training::{COMPACT_REVISION, Outcome, PAIR_REVISION, REVISION},
    contracts::captions::{CaptionClaimWish, CaptionEnd, CaptionOffer},
    photos::media::ByteIdentity,
};
use std::collections::VecDeque;

/// The claim of a photo lasts six minutes, the longest answer of a model five.
pub(crate) const HANDOVER: Duration = Duration::from_secs(35);

/// A photo that waits for a caption.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Offer {
    pub id: i64,
    /// The number of the owner's request for it.
    pub request: Option<Uuid>,
    /// It has a caption and is to get another one.
    pub captioned: bool,
}
pub(crate) struct Photo {
    pub identity: ByteIdentity,
    pub bytes: Vec<u8>,
    /// Another check here would refuse the uncertain photos that the server kept.
    pub checked: bool,
    pub claimed: Instant,
}
pub(crate) enum Taken {
    Photo(Photo),
    /// Another computer has it.
    Busy,
    /// Its file cannot be read there at present.
    Unavailable,
}
pub(crate) trait Desk {
    /// The next photo without a caption, newest first, or `None` after the last one. One that
    /// is not taken stays as it is.
    async fn offer(&mut self) -> Result<Option<Offer>>;
    /// Claims the offered photo for a model. Every photo that is taken has to be finished.
    async fn take(&mut self, recipe: Recipe, provider: &str, model: &str) -> Result<Taken>;
    /// An error means that nobody knows whether the server has the answer.
    async fn finish(&mut self, outcome: &Outcome) -> Result<CaptionEnd>;
}

/// The server that this computer is connected to.
pub(crate) struct ServerDesk {
    server: CaptionServer,
    archive: Uuid,
    page: VecDeque<CaptionOffer>,
    before: i64,
    ended: bool,
    offered: Option<CaptionOffer>,
    ticket: Option<Uuid>,
}
impl ServerDesk {
    /// Asks for the first photos already, so whether the server answers is known.
    pub async fn open(server: CaptionServer, archive: Uuid) -> Result<Self> {
        let mut desk = Self {
            server,
            archive,
            page: VecDeque::new(),
            before: i64::MAX,
            ended: false,
            offered: None,
            ticket: None,
        };
        desk.turn_page().await?;
        Ok(desk)
    }
    /// The photos that are offered next.
    pub fn on_this_page(&self) -> Vec<i64> {
        self.page.iter().map(|offer| offer.photo).collect()
    }
    async fn turn_page(&mut self) -> Result<()> {
        let page = self.server.waiting(self.before).await?;
        if page.archive != self.archive {
            return Err("archive".into());
        }
        self.ended = page.photos.is_empty();
        self.page = page.photos.into();
        Ok(())
    }
}
impl Desk for ServerDesk {
    async fn offer(&mut self) -> Result<Option<Offer>> {
        if self.page.is_empty() && !self.ended {
            self.turn_page().await?;
        }
        self.offered = self.page.pop_front();
        let Some(offer) = &self.offered else {
            return Ok(None);
        };
        // Whatever the server says, a pass comes to its end.
        if !(1..self.before).contains(&offer.photo) {
            return Err("order".into());
        }
        self.before = offer.photo;
        Ok(Some(Offer {
            id: offer.photo,
            request: offer.request,
            captioned: offer.captioned,
        }))
    }
    async fn take(&mut self, recipe: Recipe, provider: &str, model: &str) -> Result<Taken> {
        let offer = self.offered.as_ref().ok_or("offer")?;
        let Some(bytes) = self.server.photo(offer.photo, &offer.identity).await? else {
            return Ok(Taken::Unavailable);
        };
        let writer = CaptionClaimWish {
            provider: provider.to_owned(),
            model: model.to_owned(),
            recipe: match recipe {
                Recipe::Original => REVISION,
                Recipe::Compact => COMPACT_REVISION,
                Recipe::Pair => PAIR_REVISION,
            }
            .to_owned(),
        };
        let claimed = Instant::now();
        self.ticket = self.server.claim(offer.photo, &writer).await?;
        if self.ticket.is_none() {
            return Ok(Taken::Busy);
        }
        Ok(Taken::Photo(Photo {
            identity: offer.identity.clone(),
            bytes,
            checked: offer.person_checked,
            claimed,
        }))
    }
    async fn finish(&mut self, outcome: &Outcome) -> Result<CaptionEnd> {
        let photo = self.offered.as_ref().ok_or("offer")?.photo;
        let ticket = self.ticket.take().ok_or("ticket")?;
        Ok(self.server.finish(photo, ticket, outcome).await?)
    }
}

/// Why the server cannot be used, for the screen. `None` when the reason is another one.
pub(crate) fn away(error: &(dyn std::error::Error + 'static)) -> Option<&'static str> {
    match error.downcast_ref()? {
        Refusal::Away(reason) => Some(reason),
        Refusal::Unread(_) => Some("server_unread"),
        Refusal::Rests | Refusal::Failed => None,
    }
}
