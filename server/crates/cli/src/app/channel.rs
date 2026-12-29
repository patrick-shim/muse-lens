//! The local channel of the running app: `clients/desktop/src/main/requests/control.ts`.
use crate::outcome::{Exit, Failure};
use serde_json::Value;
use std::{path::Path, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, ReadHalf};

/// The app answers a choice of a profile once stopped work was put aside, which takes a while.
const ANSWER: Duration = Duration::from_secs(180);

trait Pipe: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Pipe for T {}

/// Answers of the app, one per line.
pub(super) struct Answers {
    reader: BufReader<ReadHalf<Box<dyn Pipe>>>,
    _writer: tokio::io::WriteHalf<Box<dyn Pipe>>,
}

/// It went away while somebody followed it.
pub(super) fn ended() -> Failure {
    Failure::away("앱이 닫혔습니다. 다시 켜면 멈춘 곳부터 이어집니다: muselens app start")
}

pub(super) fn closed() -> Failure {
    Failure::away("앱이 켜져 있지 않습니다. muselens app start로 켜세요.")
}

#[cfg(unix)]
async fn connect(address: &str) -> std::io::Result<Box<dyn Pipe>> {
    Ok(Box::new(tokio::net::UnixStream::connect(address).await?))
}

#[cfg(windows)]
async fn connect(address: &str) -> std::io::Result<Box<dyn Pipe>> {
    use tokio::net::windows::named_pipe::ClientOptions;
    /// Every instance of the pipe is taken for a moment.
    const PIPE_BUSY: i32 = 231;
    for _ in 0..100 {
        match ClientOptions::new().open(address) {
            Err(error) if error.raw_os_error() == Some(PIPE_BUSY) => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            opened => return Ok(Box::new(opened?)),
        }
    }
    Err(std::io::ErrorKind::TimedOut.into())
}

impl Answers {
    /// The next answer, or nothing once the app ended the connection.
    pub async fn next(&mut self) -> Result<Option<Value>, Failure> {
        let mut line = String::new();
        let read = self.reader.read_line(&mut line).await;
        // Half a line is what an app leaves that was ended while it wrote.
        if read.is_err() || !line.ends_with('\n') {
            return Ok(None);
        }
        let answer: Value = serde_json::from_str(&line)
            .map_err(|_| Failure::unexpected("앱의 답을 읽지 못했습니다."))?;
        if answer["ok"] == true {
            return Ok(Some(answer));
        }
        let code = answer["code"].as_str().unwrap_or("refused");
        let message = answer["message"].as_str().unwrap_or(match code {
            "unknown_request" => {
                "앱이 이 요청을 모릅니다. 앱과 muselens의 버전이 같은지 확인하세요."
            }
            _ => "앱이 받아들이지 않았습니다. muselens app logs로 이유를 볼 수 있습니다.",
        });
        // A window has no button then. Here it was asked for, so it is said where to look.
        let look = if code == "nothing_to_do" {
            " muselens app status로 지금 무엇을 하는지 볼 수 있습니다."
        } else {
            ""
        };
        Err(Failure::new(
            Exit::Refused,
            code,
            format!("{message}{look}"),
        ))
    }
}

/// Ask the app that keeps its data in `folder`.
pub(super) async fn open(folder: &Path, mut request: Value) -> Result<Answers, Failure> {
    let file = folder
        .join("Operations")
        .join("Control")
        .join("control.json");
    let known: Value = std::fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or_else(closed)?;
    let address = known["address"].as_str().ok_or_else(closed)?;
    // The file stays when the app was killed, and then nobody listens.
    let pipe = connect(address).await.map_err(|_| closed())?;
    let (reader, mut writer) = tokio::io::split(pipe);
    request["token"] = known["token"].clone();
    writer
        .write_all(format!("{request}\n").as_bytes())
        .await
        .map_err(|_| closed())?;
    Ok(Answers {
        reader: BufReader::new(reader),
        _writer: writer,
    })
}

/// Ask for something that has one answer.
pub(super) async fn ask(folder: &Path, request: Value) -> Result<Value, Failure> {
    let answer = async { open(folder, request).await?.next().await };
    tokio::time::timeout(ANSWER, answer)
        .await
        .map_err(|_| Failure::away("앱이 제때 답하지 않았습니다."))??
        .ok_or_else(|| {
            Failure::cut_off("앱이 답하기 전에 닫혔습니다. 시킨 일이 됐는지는 앱을 다시 켜고 muselens app status로 확인하세요.")
        })
}
