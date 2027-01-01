//! Every address of the administration that the commands use. The server's tests compare
//! this list with what it serves, so a screen without a command does not pass.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Route {
    pub method: &'static str,
    pub path: &'static str,
}

macro_rules! routes {
    ($($name:ident = $method:literal $path:literal;)*) => {
        $(pub const $name: Route = Route { method: $method, path: $path };)*
        pub const ROUTES: &[Route] = &[$($name),*];
    };
}

routes! {
    HEALTH = "GET" "/healthz";
    READY = "GET" "/readyz";
    LOGIN_PAGE = "GET" "/login";
    LOGIN = "POST" "/login";
    LOGOUT = "POST" "/logout";
    SESSION = "GET" "/web/v1/session";
    OVERVIEW = "GET" "/web/v1/overview";
    PROGRESS = "GET" "/web/v1/progress";
    EVENTS = "GET" "/web/v1/events";
    PROFILES = "GET" "/web/v1/profiles";
    PROFILE_ADD = "POST" "/web/v1/profiles";
    PROFILE_EDIT = "PUT" "/web/v1/profiles/{id}";
    PROFILE_PAUSE = "POST" "/web/v1/profiles/{id}/pause";
    PROFILE_RESUME = "POST" "/web/v1/profiles/{id}/resume";
    PROFILE_ARCHIVE = "POST" "/web/v1/profiles/{id}/archive";
    PROFILE_RESTORE = "POST" "/web/v1/profiles/{id}/restore";
    PROFILE_PRIORITY = "POST" "/web/v1/profiles/{id}/priority";
    PROFILE_SKIPPED = "GET" "/web/v1/profiles/{id}/skipped";
    PROFILE_RETRY = "POST" "/web/v1/profiles/{id}/skipped/retry";
    PROFILE_RECORDS = "GET" "/web/v1/profiles/records";
    PROFILE_SETTINGS = "PUT" "/web/v1/profiles/{id}/settings";
    PROFILE_DELETE_PLAN = "POST" "/web/v1/profiles/delete/plan";
    PROFILE_DELETE = "POST" "/web/v1/profiles/delete";
    JOBS = "GET" "/web/v1/jobs";
    JOB_CANCEL = "POST" "/web/v1/jobs/{job_id}/cancel";
    JOBS_CANCEL = "POST" "/web/v1/jobs/cancel";
    CONFIGURATION = "GET" "/web/v1/configuration";
    CONFIGURATION_CREATE = "POST" "/web/v1/configuration";
    CONFIGURATION_ACTIVATE = "POST" "/web/v1/configuration/{revision_id}/activate";
    COMPUTERS = "GET" "/web/v1/computers";
    COMPUTER_INSTALLER = "GET" "/web/v1/computers/installers/{file}";
    COMPUTER_ACCEPT = "POST" "/web/v1/computers/requests/{id}/accept";
    COMPUTER_DECLINE = "POST" "/web/v1/computers/requests/{id}/decline";
    COMPUTER_NAME = "POST" "/web/v1/computers/{id}/name";
    COMPUTER_ORDER = "POST" "/web/v1/computers/{id}/order";
    COMPUTER_DISCONNECT = "POST" "/web/v1/computers/{id}/disconnect";
    COMPUTER_CODE = "POST" "/web/v1/computers/code";
    STORAGE = "GET" "/web/v1/storage";
    STORAGE_REGISTER = "POST" "/web/v1/storage";
    DATABASE = "GET" "/storage/database";
    DATABASE_ACTION = "POST" "/storage/database";
    PHOTOS = "GET" "/web/v1/photos/records";
    GALLERY = "GET" "/web/v1/photos";
    GALLERY_COUNTS = "GET" "/web/v1/photos/counts";
    GALLERY_CAPTIONS_MISSING = "GET" "/web/v1/captions/missing";
    GALLERY_FOLDERS = "GET" "/web/v1/photos/folders";
    GALLERY_PHOTO = "GET" "/web/v1/photos/{id}";
    GALLERY_SMALL = "GET" "/web/v1/photos/{id}/thumb/{size}";
    GALLERY_ORIGINAL = "GET" "/web/v1/photos/{id}/original";
    GALLERY_CAPTION = "PUT" "/web/v1/photos/{id}/caption";
    GALLERY_CAPTION_LENGTH = "POST" "/web/v1/captions/length";
    GALLERY_CAPTION_CHOOSE = "PUT" "/web/v1/photos/{id}/caption/current";
    GALLERY_CAPTION_REWRITE = "POST" "/web/v1/photos/{id}/caption/job";
    GALLERY_CAPTION_CANCEL = "POST" "/web/v1/photos/{id}/caption/job/cancel";
    SAME = "GET" "/web/v1/duplicates/same";
    SAME_PLAN = "GET" "/web/v1/duplicates/same/plan";
    SAME_KEEP_ONE = "POST" "/web/v1/duplicates/same/keep-one";
    SAME_KEEP_ALL = "POST" "/web/v1/duplicates/same/keep-all";
    SIMILAR = "GET" "/web/v1/duplicates/similar";
    SIMILAR_DISMISS = "POST" "/web/v1/duplicates/similar/dismiss";
    TRASH = "GET" "/web/v1/trash";
    TRASH_PUT = "POST" "/web/v1/trash";
    TRASH_RESTORE = "POST" "/web/v1/trash/restore";
    TRASH_DELETE = "POST" "/web/v1/trash/delete";
    ARCHIVE_CHECK = "GET" "/web/v1/archive-check";
    ARCHIVE_CHECK_RUN = "POST" "/web/v1/archive-check/run";
    ARCHIVE_CHECK_ANSWER = "POST" "/web/v1/archive-check/answer";
    ARCHIVE_CHECK_SCHEDULE = "POST" "/web/v1/archive-check/schedule";
    RECORDS_CHECK = "GET" "/web/v1/records-check";
    AUDIT = "GET" "/web/v1/audit";
    APP_SETTINGS = "GET" "/web/v1/app-settings";
    APP_SETTINGS_CHANGE = "POST" "/web/v1/app-settings";
    APP_SETTINGS_HISTORY = "GET" "/web/v1/app-settings/history";
    PASSWORD_CHANGE = "POST" "/web/v1/password";
    SPEED = "GET" "/web/v1/speed";
    SPEED_CHANGE = "POST" "/web/v1/speed";
    ROTA = "GET" "/web/v1/rota";
    ROTA_CHANGE = "POST" "/web/v1/rota";
    PHOTO_CHOICE = "GET" "/web/v1/photo-choice";
    PHOTO_CHOICE_CHANGE = "POST" "/web/v1/photo-choice";
    UPDATE = "GET" "/web/v1/update";
    UPDATE_AGREE = "POST" "/web/v1/update/agree";
    PHONES = "GET" "/web/v1/phones";
    PHONE_REMOVE = "POST" "/web/v1/phones/{id}/remove";
    PHONE_TRY = "POST" "/web/v1/phones/{id}/try";
    MAINTENANCE = "GET" "/web/v1/maintenance";
    MAINTENANCE_CHANGE = "POST" "/web/v1/maintenance";
}
