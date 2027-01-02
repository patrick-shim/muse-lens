//! What a computer that writes captions and the server say to each other. The computer asks
//! what waits, claims one photo after another for a model, reads its bytes as every photo of
//! the library is read, and says what became of it.
use crate::{
    Error, Result,
    captions::{training, training::Outcome},
    photos::media::ByteIdentity,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// `GET /api/v1/captions/waiting?before=N`: photos of the archive that still get a caption, with
/// numbers below `before`, newest first. An empty page is the end. With `asked=true` only
/// those that the owner asked for, which come before all others.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CaptionOffers {
    /// The archive of these photos. A computer that was set up for another one stops here.
    pub archive: Uuid,
    pub photos: Vec<CaptionOffer>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CaptionOffer {
    pub photo: i64,
    pub identity: ByteIdentity,
    /// Its person check is done, or the owner asked for the caption. Another check would
    /// refuse the uncertain photos that the server kept.
    pub person_checked: bool,
    /// The number of the owner's request. A new one is worth another try with every model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<Uuid>,
    /// It has a caption already, and the owner asked for another one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub captioned: bool,
}

/// `POST /api/v1/photos/{id}/caption/claim`. A claim lasts six minutes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CaptionClaimWish {
    pub provider: String,
    pub model: String,
    /// The recipe of `training` that the model is asked with.
    pub recipe: String,
}
impl CaptionClaimWish {
    pub fn validate(&self) -> Result<()> {
        (training::writer(&self.provider, &self.model)
            && training::recipe(&self.provider, &self.recipe))
        .then_some(())
        .ok_or_else(|| Error::invalid("This writer of captions is not known."))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CaptionClaimed {
    /// `None`: another computer has the photo, or it gets no caption any more.
    pub ticket: Option<Uuid>,
}

/// `POST /api/v1/photos/{id}/caption/finish`. Whatever it says, the claim has ended then.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CaptionFinish {
    pub ticket: Uuid,
    pub outcome: Outcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaptionEnd {
    Saved,
    /// The server knows now that nobody is in the photo, and does not offer it again.
    Noted,
    /// Nothing was kept, and the photo may wait for the next computer.
    Rejected,
}
impl CaptionEnd {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Saved => "saved",
            Self::Noted => "noted",
            Self::Rejected => "rejected",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CaptionFinished {
    pub ended: CaptionEnd,
}
