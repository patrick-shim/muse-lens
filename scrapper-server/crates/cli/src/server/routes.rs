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
    OVERVIEW = "GET" "/";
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
    PROFILE_RECORDS = "GET" "/profiles";
    PROFILE_SETTINGS = "POST" "/profiles/{profile_id}/settings";
    PROFILE_DELETE_PLAN = "POST" "/profiles/delete/confirm";
    PROFILE_DELETE = "POST" "/profiles/delete";
    JOBS = "GET" "/jobs";
    JOB_CANCEL = "POST" "/jobs/{job_id}/cancel";
    QUEUE_CANCEL_PLAN = "POST" "/jobs/queue-cancel/confirm";
    QUEUE_CANCEL = "POST" "/jobs/queue-cancel";
    CONFIGURATION = "GET" "/configuration";
    CONFIGURATION_CREATE = "POST" "/configuration";
    CONFIGURATION_ACTIVATE = "POST" "/configuration/{revision_id}/activate";
    COMPUTERS = "GET" "/clients";
    COMPUTER_CODE = "POST" "/clients/enrollment";
    COMPUTER_REVOKE = "POST" "/clients/{agent_id}/revoke";
    STORAGE = "GET" "/storage";
    STORAGE_REGISTER = "POST" "/storage";
    DATABASE = "GET" "/storage/database";
    DATABASE_ACTION = "POST" "/storage/database";
    PHOTOS = "GET" "/photos";
    AUDIT = "GET" "/audit";
    UPDATE = "GET" "/web/v1/update";
    UPDATE_AGREE = "POST" "/web/v1/update/agree";
}
