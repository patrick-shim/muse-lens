//! `app`: the running app on this computer, by the same requests that its screens make.
mod channel;
mod launch;
mod watch;

use crate::{
    logs::{self, Logs},
    outcome::{Done, Exit, Failure, Out, agreed},
    profiles::{Ask, Door, ProfileCommand, Step},
    show::{self, text},
};
use muselens_core::{
    app_folder::AppFolder,
    situations::{self, Folder, Situation},
};
use serde_json::{Value, json};
use std::{io::Read, path::Path, path::PathBuf};

#[derive(clap::Args)]
pub struct AppArguments {
    /// 앱의 데이터 폴더. 적지 않으면 설치한 앱의 폴더
    #[arg(long, env = "MUSELENS_APP_DATA", hide_env_values = true, global = true)]
    data: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Args)]
struct Wait {
    /// 끝날 때까지 기다리기
    #[arg(long)]
    wait: bool,
    /// --wait으로 기다릴 가장 긴 시간(초)
    #[arg(long, default_value_t = 3600, requires = "wait")]
    timeout: u64,
}

#[derive(clap::Args)]
#[group(required = true, multiple = false)]
struct Choice {
    /// 프로필 이름
    profile: Option<String>,
    /// 켜 둔 프로필 모두
    #[arg(long)]
    all: bool,
}

#[derive(clap::Subcommand)]
enum Command {
    /// 앱을 창 없이 켜기
    Start(launch::Start),
    /// 하던 일을 안전하게 멈추고 앱 끝내기
    Quit,
    /// 앱 창 열기
    Open {
        #[arg(value_parser = SCREENS)]
        screen: Option<String>,
    },
    /// 지금 무엇을 하는지
    Status {
        /// 바뀔 때마다 계속 보여 줍니다
        #[arg(long)]
        watch: bool,
    },
    /// 수집이 끝나거나 멈출 때까지 기다리기
    Wait {
        /// 가장 긴 시간(초)
        #[arg(long, default_value_t = 3600)]
        timeout: u64,
    },
    /// 받을 프로필 고르기
    Choose(Choice),
    /// 받기 시작하기. 멈춘 일이 있으면 이어서 합니다
    Collect {
        /// 이 프로필을 고른 뒤에. 적지 않으면 지금 고른 것
        #[arg(conflicts_with = "all")]
        profile: Option<String>,
        /// 켜 둔 프로필 모두를 고른 뒤에
        #[arg(long)]
        all: bool,
        #[command(flatten)]
        wait: Wait,
    },
    /// 일시정지. 하던 사진까지 마무리될 때까지 기다립니다
    Pause,
    /// 그만두고 하던 일을 옮겨 두기. 다른 프로필을 고를 수 있고, 다시 고르면 이어서 합니다
    Stop,
    /// 이어서 하기
    Resume {
        #[command(flatten)]
        wait: Wait,
    },
    /// 실패한 작업 다시 하기
    Retry {
        #[command(flatten)]
        wait: Wait,
    },
    /// 기다린 뒤 저절로 이어서 하기를 취소
    CancelWait,
    /// 서버에 연결하기. 코드는 muselens server computers code로 만듭니다
    Connect {
        /// 연결 코드가 든 파일. -이면 표준 입력
        #[arg(long)]
        code_file: PathBuf,
        /// 서버에 보일 이 컴퓨터의 이름
        #[arg(long)]
        name: String,
    },
    /// 서버 연결 확인
    Check,
    /// 인스타그램에서 로그아웃. 새 로그인은 앱 창에서 직접 합니다
    SwitchAccount {
        #[arg(long)]
        yes: bool,
    },
    /// 서버의 프로필
    #[command(subcommand)]
    Profiles(ProfileCommand),
    /// 캡션을 만드는 컴퓨터
    #[command(subcommand)]
    Captions(Captions),
    /// 저장할 사진: any_trace는 사람이 조금이라도 보이면, person은 사람이 분명할 때만.
    /// 적지 않으면 지금 것을 보여 줍니다
    PhotoChoice {
        #[arg(value_parser = ["any_trace", "person"])]
        choice: Option<String>,
        /// any_trace일 때 이 점수부터 저장하기. 0.01부터 확실한 사람의 점수 아래까지, 소수 셋째 자리까지
        #[arg(long, requires = "choice")]
        from: Option<f64>,
    },
    /// 수집 속도: slow는 천천히, normal은 보통, fast는 빠르게. 모든 컴퓨터에 다음 동작부터
    /// 적용됩니다. fast는 인스타그램이 요청을 막을 가능성이 더 큽니다. 적지 않으면 지금 것을 보여 줍니다
    Speed {
        #[arg(value_parser = ["slow", "normal", "fast"])]
        speed: Option<String>,
    },
    /// 기준을 정하려고 서버의 사진 일부를 이 컴퓨터에서 다시 판정해 보기. 저장된 사진은 그대로입니다
    #[command(subcommand)]
    PhotoTrial(Trial),
    /// 컴퓨터를 켜면 앱도 켜고 하던 일을 이어서 하기
    AutoResume { state: Switch },
    /// 오래 걸린 수집이 끝나면 알리기
    Notify { state: Switch },
    /// 메뉴 아래에 흐르는 전광판을 보이거나 숨기기
    Ticker { state: Switch },
    /// 이 컴퓨터가 지금 얼마나 바쁜지: CPU, GPU, 메모리, 디스크, 네트워크. 잴 수 없는 것은 빼고 보여 줍니다
    Machine,
    /// 앱의 새 버전
    #[command(subcommand)]
    Update(Update),
    /// 화면 색
    Theme {
        #[arg(value_parser = ["system", "light", "dark"])]
        theme: String,
    },
    /// 서버의 사진 화면을 브라우저로 열기
    Gallery,
    /// 앱 화면의 알림 닫기
    Dismiss,
    /// 앱이 로그인, 설정, 기록을 두는 폴더. 앱이 꺼져 있어도 볼 수 있습니다
    Folder,
    /// 앱의 기록. 앱이 꺼져 있어도 볼 수 있습니다. --follow는 앱이 끝나면 함께 끝납니다
    Logs(Logs),
}

#[derive(clap::ValueEnum, Clone, Copy, PartialEq)]
enum Switch {
    On,
    Off,
}

#[derive(clap::Subcommand)]
enum Trial {
    /// 살펴보기 시작하기
    Start {
        /// 살펴볼 사진 수
        #[arg(long, default_value_t = 500, value_parser = clap::value_parser!(u16).range(1..=3000))]
        count: u16,
        #[command(flatten)]
        wait: Wait,
    },
    /// 살펴본 사진과, 지금 기준이나 다른 기준이면 몇 장을 저장하는지
    Show {
        /// 이 점수부터 저장한다면
        #[arg(long)]
        from: Option<f64>,
    },
    /// 그만 살펴보기. 지금까지 본 것은 남습니다
    Stop,
}

#[derive(clap::Subcommand)]
enum Captions {
    /// 컴퓨터와 상태
    Show,
    /// 이 컴퓨터에서 처음 시작하기: Ollama를 찾고 캡션 프로그램을 설치해 켭니다
    Setup {
        /// 쓸 모델. 적지 않으면 이 컴퓨터에 가장 맞는 것
        #[arg(long)]
        model: Option<String>,
    },
    /// 컴퓨터 넣기
    Save {
        /// 자리 0, 1, 2
        #[arg(value_parser = clap::value_parser!(u8).range(0..=2))]
        slot: u8,
        /// http://이름:포트
        #[arg(long)]
        address: String,
        #[arg(long)]
        model: String,
    },
    /// 컴퓨터 빼기
    Remove {
        #[arg(value_parser = clap::value_parser!(u8).range(0..=2))]
        slot: u8,
    },
    /// 사진 한 장에 이 시간(초)보다 오래 걸리면 다른 컴퓨터 쓰기
    Limit {
        #[arg(value_parser = clap::value_parser!(u16).range(1..=300), required_unless_present = "none")]
        seconds: Option<u16>,
        /// 한계 없음
        #[arg(long, conflicts_with = "seconds")]
        none: bool,
    },
    /// 누가 쓸지: auto는 앱이 고르고, own은 이 컴퓨터만, chosen은 적은 자리만 그 순서로
    Choice {
        #[arg(value_parser = ["auto", "own", "chosen"])]
        mode: String,
        /// chosen일 때 쓸 자리. 예: 1,0
        #[arg(long, value_delimiter = ',', value_parser = clap::value_parser!(u8).range(0..=3),
            required_if_eq("mode", "chosen"))]
        order: Vec<u8>,
    },
    /// 컴퓨터에 이름 붙이기. 이름을 적지 않으면 붙인 이름을 지웁니다
    Name { slot: u8, name: Option<String> },
    /// 컴퓨터를 지금 다시 재기
    Check,
    /// 상태 다시 읽기
    Refresh,
    /// 캡션을 쓰지 못한 사진을 다시 써 보기. 사진 번호를 적지 않으면 모두
    Retry {
        /// show의 "사진" 번호
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        photos: Vec<i64>,
    },
}

#[derive(clap::Subcommand)]
enum Update {
    /// 앱과 서버의 버전, 이 버전에서 바뀐 것, 새 버전이 있는지
    Show,
    /// 기다리지 않고 지금 바꾸기. 하던 일은 멈췄다가 이어서 합니다
    Install,
}

const SCREENS: [&str; 5] = ["collect", "captions", "profiles", "history", "settings"];

/// Where the installed app keeps its data. It changes once, when the app moves what an earlier
/// version left.
pub(crate) fn usual() -> Option<PathBuf> {
    Some(AppFolder::of_this_computer()?.in_use().to_owned())
}

/// Also while the app is closed.
fn folder_of(data: &Path, out: &Out) {
    let former = AppFolder::of_this_computer().map(|folder| folder.former);
    let left = former.filter(|former| former.is_dir());
    // Only what can be seen from outside the app. Its log says why.
    let state = left.as_ref().map(|former| {
        if former == data {
            Folder::Running
        } else {
            Folder::Both
        }
    });
    let facts = json!({
        "folder": data,
        "used": data.is_dir(),
        "former": left,
        "state": state.map(Folder::name),
    });
    out.tell(&facts, || {
        let mut words = data.display().to_string();
        if let (Some(former), Some(state)) = (&left, state) {
            let said = state.words();
            words += &format!("\n{}: {}\n{}", said.title, former.display(), said.doing);
            if let Some(can) = said.you_can {
                words += &format!(" {can}");
            }
        }
        words
    });
}

/// The running app.
struct App<'a> {
    folder: &'a Path,
    out: &'a Out,
}

impl Door for App<'_> {
    async fn ask(&self, ask: Ask, body: Option<Value>) -> Result<Value, Failure> {
        let (method, path) = match ask {
            Ask::Find(query) => ("GET", query),
            Ask::Add => ("POST", String::new()),
            Ask::Edit(id) => ("PUT", format!("/{id}")),
            Ask::Skipped(id, query) => ("GET", format!("/{id}/skipped{query}")),
            Ask::Retry(id) => ("POST", format!("/{id}/skipped/retry")),
            Ask::Step(id, step) => {
                let step = match step {
                    Step::Pause => "pause",
                    Step::Resume => "resume",
                    Step::Archive => "archive",
                    Step::Restore => "restore",
                    Step::Priority => "priority",
                };
                ("POST", format!("/{id}/{step}"))
            }
        };
        let mut request = json!({"method": method, "path": path});
        if let Some(body) = body {
            request["body"] = body;
        }
        let request = json!({"ask": "profiles", "request": request});
        let mut reply = channel::ask(self.folder, request).await?;
        let mut answer = reply["answer"].take();
        match answer["status"].as_u64() {
            Some(200..300) => Ok(answer["body"].take()),
            None | Some(0 | 502..=504) => Err(Failure::away("앱이 서버에 닿지 못했습니다.")),
            Some(_) => {
                let code = answer["body"]["code"].as_str().unwrap_or("refused");
                let message = match code {
                    "app_not_connected" => "앱이 아직 서버에 연결되지 않았습니다.",
                    "app_refused" => "서버가 이 앱의 연결을 받아들이지 않습니다.",
                    "server_too_old" => "서버가 이 요청을 모르는 옛 버전입니다.",
                    _ => answer["body"]["message"]
                        .as_str()
                        .unwrap_or("서버가 받아들이지 않았습니다."),
                };
                Err(Failure::new(Exit::Refused, code, message).with(json!({"answer": answer})))
            }
        }
    }
}

impl App<'_> {
    async fn command(&self, command: Value) -> Done {
        channel::ask(self.folder, json!({"ask": "command", "command": command})).await?;
        Ok(())
    }
    /// Asks for something that is over with the answer.
    async fn once(&self, command: Value) -> Done {
        self.command(command).await?;
        self.said().await
    }
    /// A request was taken: tells it, with what the app says about it.
    async fn said(&self) -> Done {
        let view = self.view().await?;
        self.out.tell(
            &json!({"done": true, "said": view["said"], "run": view["run"]}),
            || match &view["said"] {
                Value::Null => "했습니다.".into(),
                said => text(said),
            },
        );
        Ok(())
    }
    async fn view(&self) -> Result<Value, Failure> {
        let mut answer = channel::ask(self.folder, json!({"ask": "view"})).await?;
        Ok(answer["view"].take())
    }
    async fn choose(&self, profile: Option<String>) -> Done {
        self.command(match profile {
            Some(name) => {
                json!({"type": "select-profile", "name": name.trim_start_matches('@').to_lowercase()})
            }
            None => json!({"type": "all-profiles"}),
        })
        .await
    }
    /// Asks for work, and waits for its end when that is wanted.
    async fn work(&self, kind: &str, wait: Wait) -> Done {
        self.command(json!({"type": kind})).await?;
        if wait.wait {
            watch::wait(self.folder, wait.timeout, true, self.out).await
        } else {
            self.said().await
        }
    }
    /// Ends work safely, which finishes the photos at hand first.
    async fn halt(&self, kind: &str) -> Done {
        self.command(json!({"type": kind})).await?;
        let still = |view: &Value| (view["run"]["state"] != "working").then_some(Ok(()));
        watch::until(self.folder, 120, still).await?;
        self.said().await
    }
    /// What was judged to draw the line by. Whoever waited for a trial that ended early by
    /// itself hears of a failure, with what was judged until then.
    async fn trial(&self, from: Option<f64>, waited: bool) -> Done {
        let mut request = json!({"ask": "trial"});
        if let Some(from) = from {
            request["from"] = json!(from);
        }
        let mut found = channel::ask(self.folder, request).await?;
        if let Some(fields) = found.as_object_mut() {
            fields.remove("ok");
        }
        let trial = &found["trial"];
        let why = trial["why"].as_str();
        let said = || {
            if trial.is_null() {
                return "아직 살펴보지 않았습니다. muselens app photo-trial start로 시작합니다."
                    .into();
            }
            let counts = &found["counts"];
            let mut words = why.map_or_else(String::new, |why| {
                let words = situations::Trial::named(why)
                    .unwrap_or(situations::Trial::Failed)
                    .words();
                let next = words.you_can.unwrap_or_default();
                format!("{}. {} {next}\n", words.title, words.doing)
            });
            if counts.is_null() {
                return words + "서버의 지금 기준을 아직 몰라 비교하지 못했습니다.";
            }
            words += &format!(
                "{} 사진 {}장을 봤습니다(열리지 않은 사진 {}장). 최근 받을 때 본 사진을 더해 {}장입니다.\n지금 기준({}부터)이면 {}장 저장",
                match (
                    trial["state"] == "looking",
                    trial["stopped"] == true || why.is_some()
                ) {
                    (true, _) => "살펴보는 중.",
                    (_, true) => "끝까지 보지 않고 멈췄습니다.",
                    _ => "다 봤습니다.",
                },
                trial["judged"],
                trial["skipped"],
                counts["all"],
                found["line"]["now"],
                counts["now"]
            );
            if let Some(from) = from {
                words += &format!(
                    ", {from}부터면 {}장 저장\n바꾸려면 muselens app photo-choice any_trace --from {from}",
                    counts["next"]
                );
            }
            words
        };
        match why {
            Some(why) if waited => {
                Err(Failure::new(Exit::Refused, why, said()).with(json!({"trial": found})))
            }
            _ => {
                self.out.tell(&found, said);
                Ok(())
            }
        }
    }
    /// The connection to the server once it is known.
    async fn connected(&self) -> Done {
        let settled = |view: &Value| {
            let engine = &view["engine"];
            let joining = &engine["joining"];
            match engine["connection"].as_str() {
                Some("checking") => None,
                _ if joining["busy"] == true => None,
                Some("connected") | None => Some(Ok(())),
                Some(_) => {
                    let why = joining["problem"]
                        .as_str()
                        .map(str::to_owned)
                        .or_else(|| watch::why(&engine["trouble"]))
                        .unwrap_or_else(|| "서버에 연결되지 않았습니다.".into());
                    Some(Err(Failure::new(Exit::Refused, "not_connected", why)))
                }
            }
        };
        let view = watch::until(self.folder, 60, settled).await?;
        let facts =
            json!({"connection": view["engine"]["connection"], "server": view["serverVersion"]});
        self.out.tell(&facts, || "서버에 연결되어 있습니다.".into());
        Ok(())
    }

    async fn captions(&self, command: Captions) -> Done {
        match command {
            Captions::Show => {}
            Captions::Setup { model } => {
                let mut command = json!({"type": "caption-setup"});
                if let Some(model) = model {
                    command["model"] = json!(model);
                }
                self.command(command).await?;
            }
            Captions::Save {
                slot,
                address,
                model,
            } => {
                self.command(
                    json!({"type": "caption-save", "slot": slot, "address": address,
                    "model": model}),
                )
                .await?;
            }
            Captions::Remove { slot } => {
                self.command(json!({"type": "caption-remove", "slot": slot}))
                    .await?;
            }
            Captions::Limit { seconds, .. } => {
                self.command(json!({"type": "caption-limit", "seconds": seconds}))
                    .await?;
            }
            Captions::Choice { mode, order } => {
                self.command(json!({"type": "caption-choice", "mode": mode, "order": order}))
                    .await?;
            }
            Captions::Name { slot, name } => {
                let view = self.view().await?;
                let computers = view["engine"]["captions"]["computers"].as_array();
                let address = computers
                    .into_iter()
                    .flatten()
                    .find(|computer| computer["slot"] == slot && computer["address"] != "")
                    .map(|computer| &computer["address"])
                    .ok_or_else(|| {
                        Failure::new(Exit::Refused, "not_found", "그 자리에 컴퓨터가 없습니다.")
                    })?;
                let name = name.unwrap_or_default();
                self.command(json!({"type": "caption-name", "address": address, "name": name}))
                    .await?;
            }
            Captions::Check => self.command(json!({"type": "caption-check"})).await?,
            Captions::Refresh => self.command(json!({"type": "caption-refresh"})).await?,
            Captions::Retry { photos } => {
                let photos = (!photos.is_empty()).then_some(photos);
                self.command(json!({"type": "caption-retry", "photos": photos}))
                    .await?;
            }
        }
        let view = self.view().await?;
        let captions = &view["engine"]["captions"];
        let setup = &view["engine"]["captionSetup"];
        if captions.is_null() && setup.is_object() {
            self.out.tell(&json!({"setup": setup}), || first(setup));
            return Ok(());
        }
        if captions.is_null() {
            return Err(Failure::new(
                Exit::Refused,
                "not_known",
                "앱이 캡션 컴퓨터를 아직 알지 못합니다. 서버에 연결된 뒤 다시 하세요.",
            ));
        }
        self.out.tell(captions, || {
            let rows = captions["computers"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            show::table(
                &[
                    ("자리", &|row| text(&row["slot"])),
                    ("이름", &|row| text(&row["name"])),
                    ("주소", &|row| text(&row["address"])),
                    ("모델", &|row| text(&row["model"])),
                    ("상태", &|row| text(&row["status"])),
                    ("순서", &|row| text(&row["place"])),
                ],
                &rows,
            ) + &format!(
                "누가: {}\n한계(초): {}\n기다리는 사진: {}\n캡션을 쓰지 못한 사진: {}\n",
                text(&captions["mode"]),
                text(&captions["limit"]),
                text(&captions["waiting"]),
                text(&captions["given_up_total"])
            ) + &given_up(captions)
                + &no_server(captions)
        });
        Ok(())
    }
}

/// What the first setup found, and how to begin.
fn first(setup: &Value) -> String {
    if let Some(missing) = setup["state"].as_str().and_then(Situation::named) {
        let words = missing.words();
        return format!("{}. {}\n", words.title, words.you_can.unwrap_or_default());
    }
    let models: Vec<_> = setup["models"].as_array().into_iter().flatten().collect();
    format!(
        "아직 시작하지 않았습니다. `muselens app captions setup`으로 시작하세요.\n쓸 수 있는 모델: {}\n",
        models.into_iter().map(text).collect::<Vec<_>>().join(", ")
    )
}

/// The program that writes captions cannot reach the server.
fn no_server(captions: &Value) -> String {
    if captions["no_server"] != true {
        return String::new();
    }
    let words = Situation::CaptionsNoServer.words();
    let you_can = words.you_can.unwrap_or_default();
    format!("{}. {} {you_can}\n", words.title, words.doing)
}

/// The photos that no computer could write a caption for, each with its reason.
fn given_up(captions: &Value) -> String {
    let rows = captions["given_up"].as_array().cloned().unwrap_or_default();
    if rows.is_empty() {
        return String::new();
    }
    show::table(
        &[
            ("사진", &|row| text(&row["id"])),
            ("이유", &|row| text(&row["reason"])),
            ("마지막 글", &|row| text(&row["text"])),
        ],
        &rows,
    )
}

fn code(file: &Path) -> Result<String, Failure> {
    let mut code = String::new();
    let read = if file.as_os_str() == "-" {
        std::io::stdin().read_to_string(&mut code)
    } else {
        std::fs::File::open(file).and_then(|mut file| file.read_to_string(&mut code))
    };
    read.map_err(|error| Failure::usage(format!("연결 코드를 읽지 못했습니다: {error}")))?;
    Ok(code.trim().to_owned())
}

impl AppArguments {
    fn folder(&self) -> Option<PathBuf> {
        self.data.clone().or_else(usual)
    }
    /// Where the app writes what it did, once it has run.
    pub(crate) fn logs(&self) -> Option<PathBuf> {
        let operations = self.folder()?.join("Operations");
        operations.is_dir().then(|| operations.join("logs"))
    }
}

pub async fn run(arguments: AppArguments, out: &Out) -> Done {
    let folder = arguments
        .folder()
        .ok_or_else(|| Failure::usage("--data로 앱의 데이터 폴더를 적으세요."))?;
    let folder = folder.as_path();
    let app = App { folder, out };
    match arguments.command {
        Command::Start(options) => {
            let now = || arguments.data.clone().or_else(usual);
            launch::start(folder, now, options, out).await
        }
        Command::Quit => launch::quit(folder, out).await,
        Command::Open { screen } => {
            let mut request = json!({"ask": "open"});
            if let Some(screen) = screen {
                request["screen"] = json!(screen);
            }
            channel::ask(folder, request).await?;
            out.tell(&json!({"done": true}), || "창을 열었습니다.".into());
            Ok(())
        }
        Command::Status { watch } => watch::status(folder, watch, out).await,
        Command::Wait { timeout } => watch::wait(folder, timeout, false, out).await,
        Command::Choose(choice) => {
            app.choose(choice.profile).await?;
            app.said().await
        }
        Command::Collect { profile, all, wait } => {
            if profile.is_some() || all {
                app.choose(profile).await?;
            }
            app.work("collect", wait).await
        }
        Command::Pause => app.halt("pause").await,
        Command::Stop => app.halt("stop").await,
        Command::Resume { wait } => app.work("resume", wait).await,
        Command::Retry { wait } => app.work("retry", wait).await,
        Command::CancelWait => app.once(json!({"type": "cancel-wait"})).await,
        Command::Connect { code_file, name } => {
            let code = code(&code_file)?;
            app.command(json!({"type": "enroll", "code": code, "computer": name}))
                .await?;
            app.connected().await
        }
        Command::Check => {
            app.command(json!({"type": "check-connection"})).await?;
            app.connected().await
        }
        Command::SwitchAccount { yes } => {
            agreed(
                yes,
                "인스타그램에서 로그아웃합니다. 다시 로그인하려면 앱 창에서 직접 해야 합니다.",
                Value::Null,
            )?;
            let request = json!({"ask": "command", "command": {"type": "switch-account"},
                "confirmed": true});
            channel::ask(folder, request).await?;
            app.said().await
        }
        Command::Profiles(command) => crate::profiles::run(&app, command, out).await,
        Command::Captions(command) => app.captions(command).await,
        Command::PhotoChoice { choice: None, .. } => {
            let view = app.view().await?;
            let choice = &view["choice"];
            if choice.is_null() {
                return Err(Failure::new(
                    Exit::Refused,
                    "not_known",
                    "앱이 저장할 사진의 기준을 아직 알지 못합니다. 서버에 연결된 뒤 다시 하세요.",
                ));
            }
            out.tell(choice, || {
                format!(
                    "{}{}\n최근 사진 {}장 가운데 any_trace는 {}장, person은 {}장 저장",
                    text(&choice["choice"]),
                    choice["note"]
                        .as_str()
                        .map(|note| format!("\n{note}"))
                        .unwrap_or_default(),
                    choice["judged"]["all"],
                    choice["judged"]["any_trace"],
                    choice["judged"]["person"]
                )
            });
            Ok(())
        }
        Command::PhotoChoice { choice, from } => {
            let mut wanted = json!({"type": "photo-choice", "choice": choice});
            if let Some(from) = from {
                if wanted["choice"] != "any_trace" {
                    return Err(Failure::usage("--from은 any_trace와 함께 쓰세요."));
                }
                if !(0.0..=1.0).contains(&from) {
                    return Err(Failure::usage("--from은 0과 1 사이의 숫자입니다."));
                }
                wanted["from"] = json!(from);
            }
            app.command(wanted).await?;
            let view = app.view().await?;
            let choice = &view["choice"];
            out.tell(
                &json!({"done": true, "choice": choice, "run": view["run"]}),
                || match &choice["note"] {
                    Value::Null => "했습니다. 다음 수집부터 적용됩니다.".into(),
                    note => text(note),
                },
            );
            Ok(())
        }
        Command::Speed { speed } => {
            if let Some(speed) = speed {
                app.command(json!({"type": "speed", "speed": speed}))
                    .await?;
            }
            let view = app.view().await?;
            let speed = &view["speed"];
            if speed.is_null() {
                return Err(Failure::new(
                    Exit::Refused,
                    "not_known",
                    "앱이 수집 속도를 아직 알지 못합니다. 서버에 연결된 뒤 다시 하세요.",
                ));
            }
            out.tell(speed, || {
                let offers = speed["offers"].as_array().into_iter().flatten();
                let mut lines: Vec<_> = offers
                    .map(|offer| {
                        format!(
                            "{} {}: 포스트 100개에 약 {}분, 하루 최대 {}개",
                            if offer["speed"] == speed["speed"] {
                                "*"
                            } else {
                                " "
                            },
                            text(&offer["speed"]),
                            offer["minutes_for_100_posts"],
                            offer["posts_a_day"]
                        )
                    })
                    .collect();
                for used in speed["used"].as_array().into_iter().flatten() {
                    let part = |name: &str| {
                        let part = &used[name];
                        format!("포스트 {}, 목록 {}", part["posts"], part["lists"])
                    };
                    lines.push(format!(
                        "인스타그램에서 연 것: 한 시간 {} / 24시간 {} / 가장 많던 한 시간 {}",
                        part("last_hour"),
                        part("last_24_hours"),
                        part("busiest_hour")
                    ));
                }
                lines.join("\n")
            });
            Ok(())
        }
        Command::PhotoTrial(Trial::Start { count, wait }) => {
            app.command(json!({"type": "photo-trial", "count": count}))
                .await?;
            if !wait.wait {
                return app.said().await;
            }
            let ended = |view: &Value| (view["trial"]["state"] == "ended").then_some(Ok(()));
            watch::until(folder, wait.timeout, ended).await?;
            app.trial(None, true).await
        }
        Command::PhotoTrial(Trial::Show { from }) => app.trial(from, false).await,
        Command::PhotoTrial(Trial::Stop) => app.once(json!({"type": "photo-trial-stop"})).await,
        Command::AutoResume { state } => {
            app.once(json!({"type": "auto-resume", "on": state == Switch::On}))
                .await
        }
        Command::Notify { state } => {
            app.once(json!({"type": "notify", "on": state == Switch::On}))
                .await
        }
        Command::Ticker { state } => {
            app.once(json!({"type": "ticker", "on": state == Switch::On}))
                .await
        }
        Command::Machine => {
            let mut found = channel::ask(folder, json!({"ask": "machine"})).await?;
            let reading = found["reading"].take();
            out.tell(&json!({"reading": reading}), || watch::machine(&reading));
            Ok(())
        }
        Command::Update(Update::Show) => {
            let view = app.view().await?;
            let facts: Value = ["version", "build", "notes", "serverVersion", "update"]
                .into_iter()
                .map(|name| (name.to_owned(), view[name].clone()))
                .collect::<serde_json::Map<_, _>>()
                .into();
            out.tell(&facts, || watch::version(&facts));
            Ok(())
        }
        Command::Update(Update::Install) => app.once(json!({"type": "update-now"})).await,
        Command::Theme { theme } => app.once(json!({"type": "theme", "theme": theme})).await,
        Command::Gallery => app.once(json!({"type": "gallery"})).await,
        Command::Dismiss => app.once(json!({"type": "dismiss"})).await,
        Command::Folder => {
            folder_of(folder, out);
            Ok(())
        }
        Command::Logs(logs) => {
            let ended = |entry: &muselens_logs::Entry| entry.fields["code"] == "app_ended";
            logs::run(logs, &folder.join("Operations").join("logs"), out, ended).await
        }
    }
}
