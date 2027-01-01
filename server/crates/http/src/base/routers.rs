//! Which screens each address opens. The outside router is built from its own list of
//! named handlers, so a new screen stays closed outside until someone adds it there.
use axum::{
    Router,
    extract::{Request, State},
    handler::Handler,
    http::header,
    response::{IntoResponse, Response},
    routing::{MethodFilter, on},
};
use tower::ServiceExt;

/// A router that can say what it serves.
pub(crate) struct Routes<S> {
    router: Router<S>,
    served: Vec<(&'static str, &'static str)>,
}

impl<S: Clone + Send + Sync + 'static> Routes<S> {
    pub(crate) fn new() -> Self {
        Self {
            router: Router::new(),
            served: Vec::new(),
        }
    }
    fn add<H, T>(
        mut self,
        method: &'static str,
        filter: MethodFilter,
        path: &'static str,
        handler: H,
    ) -> Self
    where
        H: Handler<T, S>,
        T: 'static,
    {
        self.router = self.router.route(path, on(filter, handler));
        self.served.push((method, path));
        self
    }
    pub(crate) fn get<H: Handler<T, S>, T: 'static>(self, path: &'static str, handler: H) -> Self {
        self.add("GET", MethodFilter::GET, path, handler)
    }
    pub(crate) fn post<H: Handler<T, S>, T: 'static>(self, path: &'static str, handler: H) -> Self {
        self.add("POST", MethodFilter::POST, path, handler)
    }
    pub(crate) fn put<H: Handler<T, S>, T: 'static>(self, path: &'static str, handler: H) -> Self {
        self.add("PUT", MethodFilter::PUT, path, handler)
    }
    pub(crate) fn with_state(self, state: S) -> Router {
        self.router.with_state(state)
    }
    #[cfg(test)]
    pub(crate) fn served(&self) -> &[(&'static str, &'static str)] {
        &self.served
    }
}

/// The groups of handlers of the two addresses, merged by each router.
pub(crate) struct Screens {
    /// Pages and routes that open at home and outside.
    pub(crate) shared: Vec<Router>,
    /// Open at home only, unless the owner opens all of them outside too.
    pub(crate) home_only: Vec<Router>,
    /// Database setup, which needs HTTPS.
    pub(crate) outside_only: Vec<Router>,
}

impl Screens {
    /// The home router and the outside router.
    pub(crate) fn routers(self, all_outside: bool) -> (Router, Router) {
        let merged = |groups: &[Router], more: Vec<Router>| {
            groups
                .iter()
                .cloned()
                .chain(more)
                .fold(Router::new(), Router::merge)
        };
        let mut outside = self.outside_only;
        if all_outside {
            outside.extend(self.home_only.iter().cloned());
        }
        (
            merged(&self.shared, self.home_only),
            merged(&self.shared, outside),
        )
    }
}

#[derive(Clone)]
struct Entrances {
    outside_host: String,
    home: Router,
    outside: Router,
}

async fn enter(State(entrances): State<Entrances>, request: Request) -> Response {
    let outside = request
        .headers()
        .get(header::HOST)
        .is_some_and(|host| host.as_bytes() == entrances.outside_host.as_bytes());
    let router = if outside {
        entrances.outside
    } else {
        entrances.home
    };
    match router.oneshot(request).await {
        Ok(response) => response.into_response(),
        Err(never) => match never {},
    }
}

/// Serve each request by the router of the address it names. Each router is already
/// protected for its own host only, so an unknown host is refused by the home router.
pub(crate) fn by_address(outside_host: String, home: Router, outside: Router) -> Router {
    Router::new().fallback(enter).with_state(Entrances {
        outside_host,
        home,
        outside,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, routing::get};

    /// Every route and the addresses that open it. A new route has to be added here,
    /// and `home outside` is a decision, not a default.
    const EVERY_ROUTE: &str = "
home outside GET /app
home outside GET /app/assets/{name}
home outside GET /app/phone.js
home outside GET /app/phone.webmanifest
home outside GET /app/cleanup
home outside GET /app/collections
home outside GET /app/computers
home outside GET /app/gallery
home outside GET /app/profiles
home outside GET /app/progress
home outside GET /app/server
home outside GET /app/settings
home outside GET /audit
home outside GET /clients
home outside GET /configuration
home outside GET /jobs
home outside GET /photos
home outside GET /profiles
home outside GET /storage
home outside GET /
home outside GET /healthz
home outside GET /login
home outside POST /login
home outside POST /logout
home outside GET /readyz
home outside GET /static/icon.svg
home outside GET /static/style.css
     outside GET /storage/database
     outside POST /storage/database
home outside GET /web/v1/events
home outside GET /web/v1/profiles
home outside POST /web/v1/profiles
home outside PUT /web/v1/profiles/{id}
home outside POST /web/v1/profiles/{id}/archive
home outside POST /web/v1/profiles/{id}/pause
home outside POST /web/v1/profiles/{id}/resume
home outside POST /web/v1/profiles/{id}/restore
home outside POST /web/v1/profiles/{id}/priority
home outside GET /web/v1/profiles/{id}/skipped
home outside POST /web/v1/profiles/{id}/skipped/retry
home outside GET /web/v1/progress
home outside GET /web/v1/session
home         GET /web/v1/photos
home         GET /web/v1/photos/counts
home         GET /web/v1/photos/folders
home         GET /web/v1/photos/{id}
home         GET /web/v1/photos/{id}/thumb/{size}
home         GET /web/v1/photos/{id}/original
home         PUT /web/v1/photos/{id}/caption
home         PUT /web/v1/photos/{id}/caption/current
home         GET /web/v1/captions/missing
home         POST /web/v1/captions/length
home         POST /web/v1/photos/{id}/caption/job
home         POST /web/v1/photos/{id}/caption/job/cancel
home         GET /web/v1/duplicates/same
home         GET /web/v1/duplicates/same/plan
home         POST /web/v1/duplicates/same/keep-one
home         POST /web/v1/duplicates/same/keep-all
home         GET /web/v1/duplicates/similar
home         POST /web/v1/duplicates/similar/dismiss
home         GET /web/v1/trash
home         POST /web/v1/trash
home         POST /web/v1/trash/delete
home         POST /web/v1/trash/restore
home         GET /web/v1/archive-check
home         POST /web/v1/archive-check/run
home         POST /web/v1/archive-check/answer
home         POST /web/v1/archive-check/schedule
home         GET /web/v1/records-check
home         GET /web/v1/computers
home         GET /web/v1/computers/installers/{file}
home         POST /web/v1/computers/requests/{id}/accept
home         POST /web/v1/computers/requests/{id}/decline
home         POST /web/v1/computers/{id}/disconnect
home         POST /web/v1/computers/{id}/name
home         POST /web/v1/computers/{id}/order
home         GET /web/v1/app-settings
home         GET /web/v1/app-settings/history
home         POST /web/v1/app-settings
home         POST /web/v1/password
home         GET /web/v1/speed
home         POST /web/v1/speed
home         GET /web/v1/overview
home         GET /web/v1/profiles/records
home         PUT /web/v1/profiles/{id}/settings
home         POST /web/v1/profiles/delete/plan
home         POST /web/v1/profiles/delete
home         GET /web/v1/jobs
home         POST /web/v1/jobs/cancel
home         POST /web/v1/jobs/{job_id}/cancel
home         GET /web/v1/configuration
home         POST /web/v1/configuration
home         POST /web/v1/configuration/{revision_id}/activate
home         GET /web/v1/storage
home         POST /web/v1/storage
home         GET /web/v1/photos/records
home         GET /web/v1/audit
home         POST /web/v1/computers/code
home         GET /web/v1/rota
home         POST /web/v1/rota
home         GET /web/v1/photo-choice
home         POST /web/v1/photo-choice
home outside GET /web/v1/update
home outside POST /web/v1/update/agree
home outside GET /web/v1/maintenance
home outside POST /web/v1/maintenance
home outside GET /web/v1/phones
home outside POST /web/v1/phones
home outside POST /web/v1/phones/{id}/remove
home outside POST /web/v1/phones/{id}/try
";

    #[test]
    fn every_route_opens_where_the_list_says() {
        let shared: Vec<_> = [
            crate::web::routes().served().to_vec(),
            crate::base::pages::files::<()>().served().to_vec(),
            crate::web_v1::routes().served().to_vec(),
            crate::boundary::probes().served().to_vec(),
        ]
        .concat();
        let outside_only = crate::web::database::routes().served().to_vec();
        let home_only = [
            crate::web_v1::home_routes().served().to_vec(),
            crate::web_v1::gallery_routes().served().to_vec(),
            crate::web_v1::cleanup_routes().served().to_vec(),
            crate::web_v1::archive_check_routes().served().to_vec(),
            crate::web_v1::records_check_routes().served().to_vec(),
            crate::web_v1::speed_routes().served().to_vec(),
            crate::web_v1::rota_routes().served().to_vec(),
            crate::web_v1::computer_routes().served().to_vec(),
            crate::web_v1::operator_routes().served().to_vec(),
        ]
        .concat();
        let mut listed: Vec<String> = shared
            .iter()
            .map(|(method, path)| format!("home outside {method} {path}"))
            .chain(
                home_only
                    .iter()
                    .map(|(method, path)| format!("home         {method} {path}")),
            )
            .chain(
                outside_only
                    .iter()
                    .map(|(method, path)| format!("     outside {method} {path}")),
            )
            .collect();
        let mut expected: Vec<&str> = EVERY_ROUTE
            .lines()
            .filter(|line| !line.is_empty())
            .collect();
        let route = |line: &str| {
            let mut words: Vec<_> = line.split_whitespace().rev().take(2).collect();
            words.swap(0, 1);
            (words[1].to_owned(), words[0].to_owned())
        };
        listed.sort_by_key(|line| route(line));
        expected.sort_by_key(|line| route(line));
        assert_eq!(listed, expected);
    }

    /// Pages and their files, and what only a browser can do.
    const WITHOUT_COMMAND: &str = "
GET /
GET /app
GET /app/assets/{name}
GET /app/cleanup
GET /app/collections
GET /app/computers
GET /app/gallery
GET /app/phone.js
GET /app/phone.webmanifest
GET /app/profiles
GET /app/progress
GET /app/server
GET /app/settings
GET /audit
GET /clients
GET /configuration
GET /jobs
GET /photos
GET /profiles
GET /static/icon.svg
GET /static/style.css
GET /storage
POST /web/v1/phones
";

    /// The owner's rule since 0.00.13: what a screen can do, `muselens` can do. A new route
    /// needs a command in `crates/cli`, not a line in the list above.
    #[test]
    fn everything_the_screens_can_do_has_a_command() {
        let mut commands: Vec<String> = muselens_cli::ROUTES
            .iter()
            .map(|route| format!("{} {}", route.method, route.path))
            .chain(WITHOUT_COMMAND.lines().map(str::to_owned))
            .filter(|line| !line.is_empty())
            .collect();
        let mut routes: Vec<String> = EVERY_ROUTE
            .lines()
            .filter(|line| !line.is_empty())
            .map(|line| {
                line.replace("outside", "")
                    .replace("home", "")
                    .trim()
                    .to_owned()
            })
            .collect();
        commands.sort();
        routes.sort();
        assert_eq!(commands, routes);
    }

    async fn status(router: &Router, host: &str, path: &str) -> u16 {
        router
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .header(header::HOST, host)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
            .as_u16()
    }

    #[tokio::test]
    async fn each_address_is_served_by_its_own_router() {
        let group = |path: &str| Router::new().route(path, get(|| async { "ok" }));
        for (all_outside, home_only_outside) in [(false, 404), (true, 200)] {
            let (home, outside) = Screens {
                shared: vec![group("/shared")],
                home_only: vec![group("/home-only")],
                outside_only: vec![group("/outside-only")],
            }
            .routers(all_outside);
            let router = by_address("admin.invalid".into(), home, outside);
            for (host, path, expected) in [
                ("127.0.0.1:8081", "/shared", 200),
                ("admin.invalid", "/shared", 200),
                ("127.0.0.1:8081", "/home-only", 200),
                ("admin.invalid", "/home-only", home_only_outside),
                ("127.0.0.1:8081", "/outside-only", 404),
                ("admin.invalid", "/outside-only", 200),
            ] {
                assert_eq!(status(&router, host, path).await, expected, "{host} {path}");
            }
        }
    }
}
