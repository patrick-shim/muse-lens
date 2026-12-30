//! One signed-in visit to the administration of the server, over the same addresses and
//! with the same checks as its screens.
use super::routes::{self, Route};
use crate::outcome::{Exit, Failure};
use muselens_core::base::{
    security::{LOGIN_CSRF_COOKIE, SESSION_COOKIE},
    situations::Refusal,
};
use muselens_core::setup::admin_password;
use reqwest::{
    Response,
    header::{ACCEPT, CONTENT_TYPE, COOKIE, HOST, LOCATION, ORIGIN, RETRY_AFTER, SET_COOKIE},
    redirect::Policy,
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use url::Url;

const ANSWER: Duration = Duration::from_secs(150);

/// Where the server is and who asks. Within its container everything is known already.
#[derive(clap::Args)]
pub struct Place {
    /// 서버의 관리 주소. 서버 컨테이너 안에서는 적지 않아도 됩니다
    #[arg(
        long,
        env = "MUSELENS_SERVER",
        default_value = "http://127.0.0.1:8001",
        hide_env_values = true,
        global = true
    )]
    address: Url,
    /// 서버가 아는 자기 주소. 다른 곳에서 부르면 --address와 같습니다
    #[arg(long, env = "MUSELENS_BASE_URL", hide_env_values = true, global = true)]
    home: Option<Url>,
    /// 바깥에서 여는 관리 주소. DB 설정 명령에만 씁니다
    #[arg(
        long,
        env = "MUSELENS_ADMIN_PUBLIC_URL",
        hide_env_values = true,
        global = true
    )]
    outside: Option<Url>,
    /// 관리자 이름
    #[arg(
        long,
        env = "MUSELENS_ADMIN_USERNAME",
        hide_env_values = true,
        global = true
    )]
    username: Option<String>,
    /// 관리자 비밀번호가 든 파일
    #[arg(
        long,
        env = "MUSELENS_ADMIN_PASSWORD_FILE",
        hide_env_values = true,
        global = true
    )]
    password_file: Option<PathBuf>,
    /// The standard input can be read only once.
    #[arg(skip)]
    password: std::cell::OnceCell<String>,
}

pub(super) struct Credentials {
    pub username: String,
    pub password: String,
}

/// Where the server keeps the password that its owner chose, within its container.
const CHOSEN: &str = "MUSELENS_ADMIN_PASSWORD_CHOSEN_FILE";

/// A secret from a file, as the server reads its own, or from the standard input.
pub(super) fn secret(file: &Path) -> Result<String, Failure> {
    let read = if file.as_os_str() == "-" {
        std::io::read_to_string(std::io::stdin())
    } else {
        std::fs::read_to_string(file)
    };
    let text = read.map_err(|error| {
        Failure::usage(format!(
            "비밀번호 파일을 읽지 못했습니다: {}: {}",
            file.display(),
            crate::shared::show::why(&error)
        ))
    })?;
    Ok(text.trim().to_owned())
}

/// Another file than that of the installation is taken as it is: it does not fit to the chosen one.
fn holding(installed: &str) -> String {
    let kept = std::env::var_os(CHOSEN).and_then(|file| std::fs::read_to_string(file).ok());
    admin_password::holding(installed, kept.as_deref())
}

impl Place {
    pub(super) fn credentials(&self) -> Result<Credentials, Failure> {
        let (Some(username), Some(file)) = (&self.username, &self.password_file) else {
            return Err(Failure::usage(
                "관리자 이름과 비밀번호 파일이 필요합니다. 서버 컨테이너 안에서 실행하거나 --username과 --password-file을 붙이세요.",
            ));
        };
        let password = match self.password.get() {
            Some(password) => password.clone(),
            None => {
                let read = holding(&secret(file)?);
                self.password.get_or_init(|| read).clone()
            }
        };
        Ok(Credentials {
            username: username.clone(),
            password,
        })
    }
}

struct Session {
    cookie: String,
    csrf: String,
}

pub struct Server {
    http: reqwest::Client,
    place: Place,
    session: Option<Session>,
}

pub(super) struct Reply {
    pub status: u16,
    pub facts: Value,
    pub cookies: Vec<String>,
    location: Option<String>,
    retry_after: Option<String>,
}

impl Reply {
    /// The value of a cookie that this answer sets.
    pub fn cookie(&self, name: &str) -> Option<String> {
        self.cookies.iter().find_map(|cookie| {
            let (key, rest) = cookie.split_once('=')?;
            let value = rest.split(';').next()?;
            (key == name && !value.is_empty()).then(|| value.to_owned())
        })
    }
    /// What the server found or did, or why it refused.
    pub fn done(self) -> Result<Value, Failure> {
        let code = self.facts["code"].as_str();
        let message = self.facts["message"].as_str();
        match (self.status, self.location.as_deref()) {
            (200..300, _) => Ok(self.facts),
            (401, _) | (303, Some("/login")) => Err(Failure::new(
                Exit::Refused,
                "signed_out",
                "관리자 로그인이 끝났습니다. 다시 실행하세요.",
            )),
            // Where a page leads after it did what it was asked for.
            (303, _) => Ok(json!({"done": true})),
            (status, _) => {
                let exit = if matches!(status, 502..=504) {
                    Exit::Away
                } else {
                    Exit::Refused
                };
                // The server's own words are for a log and stay in the answer below.
                let message = match code.and_then(Refusal::named).map(Refusal::words) {
                    Some(words) => {
                        format!("{}. {}", words.title, words.here().unwrap_or_default())
                    }
                    None => message
                        .unwrap_or("서버가 받아들이지 않았습니다.")
                        .to_owned(),
                };
                Err(Failure::new(exit, code.unwrap_or("refused"), message)
                    .with(json!({"status": status, "answer": self.facts})))
            }
        }
    }
}

pub(super) struct Request<'a> {
    server: &'a Server,
    route: Route,
    path: String,
    outside: bool,
    cookie: Option<String>,
    body: Body,
}

enum Body {
    None,
    Json(Value),
    Form(Vec<(String, String)>),
}

impl Request<'_> {
    pub fn id(mut self, id: &str) -> Self {
        // The only names in a path are identities of the server, without special letters.
        if let (Some(start), Some(end)) = (self.path.find('{'), self.path.find('}')) {
            self.path.replace_range(start..=end, id);
        }
        self
    }
    /// `query` is empty or begins with `?`.
    pub fn query(mut self, query: &str) -> Self {
        self.path.push_str(query);
        self
    }
    pub fn pairs(self, pairs: &[(&str, &str)]) -> Self {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(pairs)
            .finish();
        if query.is_empty() {
            self
        } else {
            self.query(&format!("?{query}"))
        }
    }
    pub fn json(mut self, body: Value) -> Self {
        self.body = Body::Json(body);
        self
    }
    /// The fields of a page's form. The token of the session is added.
    pub fn form<K: ToString, V: ToString>(
        mut self,
        fields: impl IntoIterator<Item = (K, V)>,
    ) -> Self {
        self.body = Body::Form(
            fields
                .into_iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
        );
        self
    }
    pub fn cookie(mut self, cookie: String) -> Self {
        self.cookie = Some(cookie);
        self
    }
    /// By the outside address, for what opens only there.
    pub fn outside(mut self) -> Self {
        self.outside = true;
        self
    }
    pub async fn open(self) -> Result<Response, Failure> {
        let place = &self.server.place;
        let host = if self.outside {
            place.outside.as_ref().ok_or_else(|| {
                Failure::usage("바깥 관리 주소가 필요합니다. --outside를 붙이세요.")
            })?
        } else {
            place.home.as_ref().unwrap_or(&place.address)
        };
        let authority = match (host.host_str(), host.port()) {
            (Some(name), Some(port)) => format!("{name}:{port}"),
            (Some(name), None) => name.to_owned(),
            (None, _) => return Err(Failure::usage("서버 주소가 올바르지 않습니다.")),
        };
        let base = place.address.as_str().trim_end_matches('/');
        let method = reqwest::Method::from_bytes(self.route.method.as_bytes())
            .map_err(|_| Failure::unexpected("알 수 없는 요청입니다."))?;
        let mut request = self
            .server
            .http
            .request(method, format!("{base}{}", self.path))
            .header(HOST, authority)
            .header(ORIGIN, host.origin().ascii_serialization())
            .header(ACCEPT, "application/json");
        let session = self.server.session.as_ref();
        if let Some(cookie) = self.cookie.or_else(|| session.map(|s| s.cookie.clone())) {
            request = request.header(COOKIE, cookie);
        }
        request = match self.body {
            Body::None => request,
            Body::Json(body) => {
                if let Some(session) = session {
                    request = request.header("x-csrf-token", &session.csrf);
                }
                request
                    .header(CONTENT_TYPE, "application/json")
                    .body(body.to_string())
            }
            Body::Form(fields) => {
                let mut form = url::form_urlencoded::Serializer::new(String::new());
                form.extend_pairs(fields);
                if let Some(session) = session {
                    form.append_pair("csrf_token", &session.csrf);
                }
                request
                    .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .body(form.finish())
            }
        };
        request.send().await.map_err(away)
    }
    pub async fn send(self) -> Result<Reply, Failure> {
        let (reply, body) = self.answer().await?;
        Ok(Reply {
            facts: serde_json::from_slice(&body).unwrap_or_default(),
            ..reply
        })
    }
    /// A file of the server as it is, or why it gave none.
    pub async fn bytes(self) -> Result<Vec<u8>, Failure> {
        let (reply, body) = self.answer().await?;
        if (200..300).contains(&reply.status) {
            return Ok(body);
        }
        let facts = serde_json::from_slice(&body).unwrap_or_default();
        Err(Reply { facts, ..reply }
            .done()
            .err()
            .unwrap_or_else(|| Failure::unexpected("서버가 파일을 주지 않았습니다.")))
    }
    async fn answer(self) -> Result<(Reply, Vec<u8>), Failure> {
        let response = tokio::time::timeout(ANSWER, self.open())
            .await
            .map_err(|_| late())??;
        let header = |name| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
        };
        let reply = Reply {
            status: response.status().as_u16(),
            cookies: response
                .headers()
                .get_all(SET_COOKIE)
                .iter()
                .filter_map(|value| value.to_str().ok().map(str::to_owned))
                .collect(),
            location: header(LOCATION),
            retry_after: header(RETRY_AFTER),
            facts: Value::Null,
        };
        let body = tokio::time::timeout(ANSWER, response.bytes())
            .await
            .map_err(|_| late())?
            .map_err(away)?;
        Ok((reply, body.to_vec()))
    }
    /// What the server found or did.
    pub async fn done(self) -> Result<Value, Failure> {
        self.send().await?.done()
    }
}

fn late() -> Failure {
    Failure::cut_off(
        "서버가 제때 답하지 않았습니다. 바꾸는 일이었다면 됐는지 확인한 뒤 다시 하세요.",
    )
}

fn away(error: reqwest::Error) -> Failure {
    // The address of the error could hold a query, so it is left out.
    let error = error.without_url();
    let mut why = error.to_string();
    let mut cause = std::error::Error::source(&error);
    while let Some(next) = cause {
        why = match next.downcast_ref::<std::io::Error>() {
            Some(error) => crate::shared::show::why(error),
            None => next.to_string(),
        };
        cause = next.source();
    }
    // Only without a connection is it sure that the server never heard of it.
    if error.is_connect() || error.is_builder() {
        return Failure::away(format!(
            "서버에 연결하지 못했습니다: {why}. 서버가 켜져 있는지, --address의 주소가 맞는지 확인하세요."
        ));
    }
    Failure::cut_off(format!(
        "서버가 답하다가 끊겼습니다: {why}. 바꾸는 일이었다면 됐는지 확인한 뒤 다시 하세요."
    ))
}

impl Server {
    pub fn new(place: Place) -> Result<Self, Failure> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("muselens/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(5))
            .redirect(Policy::none())
            .no_proxy()
            .build()
            .map_err(away)?;
        Ok(Self {
            http,
            place,
            session: None,
        })
    }
    pub(super) fn to(&self, route: Route) -> Request<'_> {
        Request {
            server: self,
            route,
            path: route.path.to_owned(),
            outside: false,
            cookie: None,
            body: Body::None,
        }
    }
    pub(super) fn credentials(&self) -> Result<Credentials, Failure> {
        self.place.credentials()
    }
    pub(super) async fn sign_in(&mut self) -> Result<(), Failure> {
        let Credentials { username, password } = self.place.credentials()?;
        let page = self.to(routes::LOGIN_PAGE).send().await?;
        let Some(token) = page.cookie(LOGIN_CSRF_COOKIE) else {
            return Err(page.done().err().unwrap_or_else(|| {
                Failure::unexpected("이 주소는 MuseLens 서버의 관리 화면이 아닙니다.")
            }));
        };
        let reply = self
            .to(routes::LOGIN)
            .cookie(format!("{LOGIN_CSRF_COOKIE}={token}"))
            .form([
                ("username", username.as_str()),
                ("password", &password),
                ("csrf_token", &token),
            ])
            .send()
            .await?;
        let Some(session) = reply.cookie(SESSION_COOKIE) else {
            return Err(match (reply.status, &reply.retry_after) {
                (401, _) => Failure::new(
                    Exit::Refused,
                    "invalid_credentials",
                    "관리자 이름이나 비밀번호가 맞지 않습니다.",
                ),
                (429, seconds) => Failure::new(
                    Exit::Refused,
                    "too_many_attempts",
                    "로그인을 너무 여러 번 틀렸습니다. 잠시 뒤 다시 하세요.",
                )
                .with(json!({"retry_after_seconds": seconds})),
                _ => reply
                    .done()
                    .err()
                    .unwrap_or_else(|| Failure::unexpected("로그인하지 못했습니다.")),
            });
        };
        self.session = Some(Session {
            cookie: format!("{SESSION_COOKIE}={session}"),
            csrf: String::new(),
        });
        let known = self.to(routes::SESSION).done().await?;
        let csrf = known["csrf_token"]
            .as_str()
            .ok_or_else(|| Failure::unexpected("로그인하지 못했습니다."))?;
        if let Some(session) = &mut self.session {
            session.csrf = csrf.to_owned();
        }
        Ok(())
    }
    /// The session ends with the command, whatever became of it.
    pub(super) async fn sign_out(&self) {
        if self.session.is_some() {
            let empty: [(&str, &str); 0] = [];
            let _ = self.to(routes::LOGOUT).form(empty).send().await;
        }
    }
}
