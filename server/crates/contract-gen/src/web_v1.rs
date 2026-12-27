//! Every wire type of `/web/v1`. A new type gets one line here: `request` for a body
//! that a page sends, `response` for a body that the server sends. Types that a listed
//! type contains are included by themselves.
use muselens_core::contracts::updates::{AgreeToUpdate, ServerUpdate};
use muselens_core::contracts::web::{
    CaptionCounts, ErrorBody, Event, PhotoChoiceChange, PhotoChoiceState, PhotoSample, Profile,
    ProfileAction, ProfileChanged, ProfileCreate, ProfilePage, ProfilePriorityChange,
    ProfileUpdate, Progress, Session, SkippedPage, SkippedRetry, SpeedChange, SpeedState,
};

use crate::Registry;

pub fn registry() -> Registry {
    let mut registry = Registry::new();
    registry.response::<ErrorBody>();
    registry.response::<Event>();
    registry.response::<Session>();
    registry.response::<Profile>();
    registry.response::<ProfilePage>();
    registry.request::<ProfileCreate>();
    registry.request::<ProfileUpdate>();
    registry.request::<ProfileAction>();
    registry.request::<ProfilePriorityChange>();
    registry.response::<ProfileChanged>();
    registry.response::<SkippedPage>();
    registry.request::<SkippedRetry>();
    registry.response::<Progress>();
    registry.response::<ServerUpdate>();
    registry.request::<AgreeToUpdate>();
    registry.response::<CaptionCounts>();
    registry.response::<PhotoChoiceState>();
    registry.request::<PhotoChoiceChange>();
    registry.response::<PhotoSample>();
    registry.response::<SpeedState>();
    registry.request::<SpeedChange>();
    registry
}
