//! Every wire type of `/web/v1`. A new type gets one line here: `request` for a body
//! that a page sends, `response` for a body that the server sends. Types that a listed
//! type contains are included by themselves.
use muselens_core::computers::app_settings::CaptionComputers;
use muselens_core::contracts::app_settings::{
    AppSettingHistory, AppSettings, AppSettingsChange, SettingsChange, SettingsOfComputers,
};
use muselens_core::contracts::archive_check::{
    AnswerCheck, ArchiveCheck, ChangeCheckSchedule, RunCheck,
};
use muselens_core::contracts::captions::{
    CaptionClaimWish, CaptionClaimed, CaptionFinish, CaptionFinished, CaptionOffers,
};
use muselens_core::contracts::chosen::{Chosen, ChosenChange, ChosenLeft, ChosenNow, ChosenPassed};
use muselens_core::contracts::cleanup::{
    CleanupAnswer, FromTrash, KeepAll, KeepOne, NotSimilar, SamePage, SamePlan, SimilarPage,
    ToTrash, TrashPage,
};
use muselens_core::contracts::computers::{
    AcceptComputer, ComputerAction, Computers, DisconnectComputer, LeaveServer, NameComputer,
    OwnName, ServerLeft,
};
use muselens_core::contracts::gallery::{
    CaptionAsk, CaptionChanged, CaptionChoose, CaptionLength, CaptionMeasure, CaptionSave,
    CaptionsMissing, GalleryCounts, GalleryFolders, GalleryPage, GalleryView, PhotoDetail,
};
use muselens_core::contracts::logs::{LogBatch, LogsTaken};
use muselens_core::contracts::maintenance::{Maintenance, MaintenanceChange};
use muselens_core::contracts::operator::{
    ActivateConfiguration, Audit, CancelJob, CancelWaiting, Cancelled, ChosenProfiles,
    Configuration, JobPage, NewConfiguration, ProfileDeletion, ProfilesDeleted, RegisterStorage,
    Storage,
};
use muselens_core::contracts::orders::{OrderComputer, SayState, StateHeard};
use muselens_core::contracts::password::{PasswordChange, PasswordChanged};
use muselens_core::contracts::phones::{PhoneAdd, PhoneChange, Phones};
use muselens_core::contracts::records_check::RecordsCheck;
use muselens_core::contracts::rota::{ChangeRota, RotaAsk, RotaNext, RotaState};
use muselens_core::contracts::updates::{AgreeToUpdate, AppUpdates, ServerUpdate};
use muselens_core::contracts::web::{
    CaptionCounts, ChangePhotoChoice, ChangeSpeed, ComputersNow, ErrorBody, Event, FacePictures,
    Faces, FacesWanted, PhotoChoiceChange, PhotoChoiceState, PhotoSample, Profile, ProfileAction,
    ProfileChanged, ProfileCreate, ProfilePage, ProfilePriorityChange, ProfileUpdate, Progress,
    ServerHealth, Session, SkippedPage, SkippedRetry, SpeedChange, SpeedState,
};
use muselens_core::photos::media::AssetReceiptSnapshot;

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
    registry.response::<ServerHealth>();
    registry.response::<ComputersNow>();
    registry.response::<ServerUpdate>();
    registry.request::<AgreeToUpdate>();
    registry.response::<Maintenance>();
    registry.request::<MaintenanceChange>();
    registry.response::<Phones>();
    registry.request::<PhoneAdd>();
    registry.request::<PhoneChange>();
    registry.response::<CaptionCounts>();
    registry.response::<PhotoChoiceState>();
    registry.request::<PhotoChoiceChange>();
    registry.response::<PhotoSample>();
    registry.response::<Faces>();
    registry.request::<FacesWanted>();
    registry.response::<FacePictures>();
    registry.response::<SpeedState>();
    registry.request::<SpeedChange>();
    registry.request::<ChangeSpeed>();
    registry.request::<ChangePhotoChoice>();
    registry.response::<AppSettings>();
    registry.request::<AppSettingsChange>();
    registry.response::<SettingsOfComputers>();
    registry.request::<SettingsChange>();
    registry.request::<PasswordChange>();
    registry.response::<PasswordChanged>();
    registry.response::<AppSettingHistory>();
    registry.response::<Chosen>();
    registry.request::<ChosenChange>();
    registry.request::<ChosenPassed>();
    registry.request::<ChosenNow>();
    registry.request::<ChosenLeft>();
    registry.request::<RotaAsk>();
    registry.response::<RotaNext>();
    registry.response::<RotaState>();
    registry.request::<ChangeRota>();
    registry.response::<CaptionComputers>();
    registry.response::<GalleryPage>();
    registry.request::<GalleryView>();
    registry.response::<GalleryCounts>();
    registry.response::<CaptionsMissing>();
    registry.response::<GalleryFolders>();
    registry.response::<PhotoDetail>();
    registry.request::<CaptionSave>();
    registry.request::<CaptionChoose>();
    registry.request::<CaptionMeasure>();
    registry.response::<CaptionLength>();
    registry.request::<CaptionAsk>();
    registry.response::<CaptionChanged>();
    registry.response::<Computers>();
    registry.request::<AcceptComputer>();
    registry.request::<ComputerAction>();
    registry.request::<DisconnectComputer>();
    registry.request::<NameComputer>();
    registry.request::<OwnName>();
    registry.request::<LeaveServer>();
    registry.request::<SayState>();
    registry.response::<StateHeard>();
    registry.request::<OrderComputer>();
    registry.response::<ServerLeft>();
    registry.response::<SamePage>();
    registry.response::<SamePlan>();
    registry.response::<SimilarPage>();
    registry.request::<KeepOne>();
    registry.request::<KeepAll>();
    registry.request::<NotSimilar>();
    registry.response::<TrashPage>();
    registry.request::<ToTrash>();
    registry.request::<FromTrash>();
    registry.response::<CleanupAnswer>();
    registry.response::<ArchiveCheck>();
    registry.response::<RecordsCheck>();
    registry.request::<RunCheck>();
    registry.request::<AnswerCheck>();
    registry.request::<ChangeCheckSchedule>();
    registry.response::<JobPage>();
    registry.request::<CancelJob>();
    registry.request::<CancelWaiting>();
    registry.response::<Cancelled>();
    registry.response::<Configuration>();
    registry.request::<NewConfiguration>();
    registry.request::<ActivateConfiguration>();
    registry.response::<Storage>();
    registry.request::<RegisterStorage>();
    registry.response::<Audit>();
    registry.request::<ChosenProfiles>();
    registry.response::<ProfileDeletion>();
    registry.response::<ProfilesDeleted>();
    registry.request::<LogBatch>();
    registry.response::<LogsTaken>();
    registry
}

/// What an app and the server say to each other beside `contracts/server-api-v1.json`. The apps
/// of earlier versions speak it too, see [`crate::spoken`].
pub fn apps() -> Registry {
    let mut registry = Registry::new();
    registry.response::<ProfilePage>();
    registry.request::<ProfileCreate>();
    registry.request::<ProfileUpdate>();
    registry.request::<ProfileAction>();
    registry.request::<ProfilePriorityChange>();
    registry.response::<ProfileChanged>();
    registry.response::<SkippedPage>();
    registry.request::<SkippedRetry>();
    registry.response::<ServerHealth>();
    registry.response::<ComputersNow>();
    registry.response::<PhotoChoiceState>();
    registry.request::<PhotoChoiceChange>();
    registry.response::<PhotoSample>();
    registry.response::<Faces>();
    registry.request::<FacesWanted>();
    registry.response::<FacePictures>();
    registry.response::<SpeedState>();
    registry.request::<SpeedChange>();
    registry.response::<AppSettings>();
    registry.request::<AppSettingsChange>();
    registry.response::<Chosen>();
    registry.request::<ChosenChange>();
    registry.request::<ChosenPassed>();
    registry.request::<ChosenNow>();
    registry.request::<ChosenLeft>();
    registry.request::<LogBatch>();
    registry.response::<LogsTaken>();
    registry.response::<CaptionCounts>();
    registry.response::<CaptionOffers>();
    registry.request::<CaptionClaimWish>();
    registry.response::<CaptionClaimed>();
    registry.request::<CaptionFinish>();
    registry.response::<CaptionFinished>();
    registry.response::<AppUpdates>();
    registry.response::<AssetReceiptSnapshot>();
    registry.request::<OwnName>();
    registry.response::<OwnName>();
    registry.request::<LeaveServer>();
    registry.request::<SayState>();
    registry.response::<StateHeard>();
    registry.request::<OrderComputer>();
    registry.response::<ServerLeft>();
    registry
}
