//! Where the photos without a caption are, and where the captions go. The rules in `pass` know
//! only the trait, so the transport can be another one.
use super::*;
use scrapper_core::media::ByteIdentity;
use scrapper_core::training::{Frame, Outcome, REVISION};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};

/// The claim of a photo lasts six minutes, the longest answer of a model five.
pub(crate) const HANDOVER: Duration = Duration::from_secs(35);

pub(crate) struct Photo {
    pub identity: ByteIdentity,
    pub bytes: Vec<u8>,
    /// Another check here would refuse the uncertain photos that the server kept.
    pub checked: bool,
}
pub(crate) enum Taken {
    Photo(Photo),
    /// Another computer has it.
    Busy,
    /// Its file cannot be read there at present.
    Unavailable,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Ended {
    Saved,
    /// The server knows now that nobody is in the photo.
    Noted,
    Rejected,
}
pub(crate) trait Desk {
    /// The next photo without a caption, newest first, or `None` after the last one.
    async fn offer(&mut self) -> Result<Option<i64>>;
    async fn skip(&mut self) -> Result<()>;
    /// Claims the offered photo for a model. An error ends the connection. Every photo that is taken has to be finished.
    async fn take(&mut self, recipe: Recipe, provider: &str, model: &str) -> Result<Taken>;
    /// An error means that nobody knows whether the server has the answer.
    async fn finish(&mut self, outcome: &Outcome) -> Result<Ended>;
}

/// The server gave no answer at all, with the reason as far as ssh tells it.
#[derive(Debug)]
pub(crate) struct NoServer(pub &'static str);
impl std::fmt::Display for NoServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "The caption program cannot reach the server: {}", self.0)
    }
}
impl std::error::Error for NoServer {}

/// What ssh says, without its addresses and accounts. macOS answers `No route to host` also
/// when it does not let this program into the local network.
fn reason(said: &str) -> &'static str {
    [
        ("No route to host", "no_route"),
        ("timed out", "timed_out"),
        ("Connection refused", "refused"),
        ("Could not resolve", "no_name"),
        ("Host key verification failed", "host_key"),
        ("Permission denied", "not_accepted"),
    ]
    .into_iter()
    .find_map(|(words, code)| said.contains(words).then_some(code))
    .unwrap_or("no_answer")
}

/// The private operator program on the server, over SSH.
pub(crate) struct SshDesk {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    before: i64,
    /// The first answer, read before anybody asked for it.
    first: Option<Frame>,
    child: Child,
}
impl SshDesk {
    /// `server` is the address of this enrollment. The account is the one that ssh itself uses for it.
    pub async fn open(
        server: &str,
        client: Uuid,
        archive: Uuid,
        provider: &str,
        model: &str,
    ) -> Result<Self> {
        let server = url::Url::parse(server)?;
        let computer = server.host_str().ok_or("server")?;
        let mut child = Command::new("/usr/bin/ssh")
            .args([
                "-T",
                "-oBatchMode=yes",
                "-oConnectTimeout=8",
                "-oStrictHostKeyChecking=yes",
                "-oClearAllForwardings=yes",
                "-oForwardAgent=no",
                "-oServerAliveInterval=20",
                "-oServerAliveCountMax=3",
                "--",
                computer.trim_matches(['[', ']']),
                "cd projects/scrapper-server-core && exec unified/bin/scrapper-caption-source",
            ])
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut desk = Self {
            input: child.stdin.take().ok_or("stdin")?,
            output: BufReader::new(child.stdout.take().ok_or("stdout")?),
            before: i64::MAX,
            first: None,
            child,
        };
        let hello = json!([client, archive, model, REVISION, desk.before, provider]);
        // When ssh has ended already, the first answer tells why.
        let _ = desk.send(&hello.to_string()).await;
        Ok(desk)
    }
    /// Waits for the first answer of the server, or tells why none came.
    pub async fn met(&mut self) -> std::result::Result<(), NoServer> {
        if let Ok(first) = self.frame().await {
            self.first = Some(first);
            return Ok(());
        }
        let mut said = Vec::new();
        if let Some(errors) = self.child.stderr.take() {
            let read = async { errors.take(4096).read_to_end(&mut said).await };
            let _ = timeout(Duration::from_secs(2), read).await;
        }
        Err(NoServer(reason(&String::from_utf8_lossy(&said))))
    }
    async fn send(&mut self, value: &str) -> Result<()> {
        self.input.write_all(value.as_bytes()).await?;
        self.input.write_all(b"\n").await?;
        self.input.flush().await?;
        Ok(())
    }
    async fn frame(&mut self) -> Result<Frame> {
        if let Some(first) = self.first.take() {
            return Ok(first);
        }
        let mut line = String::new();
        timeout(
            Duration::from_secs(60),
            (&mut self.output).take(2048).read_line(&mut line),
        )
        .await??;
        Ok(serde_json::from_str(&line)?)
    }
}
impl Desk for SshDesk {
    async fn offer(&mut self) -> Result<Option<i64>> {
        match self.frame().await? {
            Frame::End => Ok(None),
            Frame::Offer(id) if id > 0 && id < self.before => {
                self.before = id;
                Ok(Some(id))
            }
            _ => Err("order".into()),
        }
    }
    async fn skip(&mut self) -> Result<()> {
        self.send("skip").await
    }
    async fn take(&mut self, recipe: Recipe, provider: &str, model: &str) -> Result<Taken> {
        let request = match recipe {
            Recipe::Original => "read",
            Recipe::Compact => "read-compact",
            Recipe::Pair => "read-pair",
        };
        // True: this follower knows Frame::Checked.
        self.send(&json!([request, provider, model, true]).to_string())
            .await?;
        let (identity, checked) = match self.frame().await? {
            Frame::Photo(identity) => (identity, false),
            Frame::Checked(identity) => (identity, true),
            Frame::Busy => return Ok(Taken::Busy),
            Frame::Unavailable => return Ok(Taken::Unavailable),
            _ => return Err("source".into()),
        };
        identity.validate()?;
        // The server reads no larger one either.
        if identity.byte_size > 20 * 1024 * 1024 {
            return Err("size".into());
        }
        let mut bytes = vec![0; usize::try_from(identity.byte_size)?];
        timeout(Duration::from_secs(45), self.output.read_exact(&mut bytes)).await??;
        if hash_bytes(&bytes)? != identity {
            return Err("photo".into());
        }
        Ok(Taken::Photo(Photo {
            identity,
            bytes,
            checked,
        }))
    }
    async fn finish(&mut self, outcome: &Outcome) -> Result<Ended> {
        self.send(&outcome.line()).await?;
        match self.frame().await? {
            Frame::Saved => Ok(Ended::Saved),
            Frame::Noted => Ok(Ended::Noted),
            Frame::Rejected => Ok(Ended::Rejected),
            _ => Err("ack".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_ssh_says_becomes_a_code_without_addresses() {
        for (said, code) in [
            (
                "ssh: connect to host 10.0.0.2 port 22: No route to host",
                "no_route",
            ),
            (
                "ssh: connect to host 10.0.0.2 port 22: Operation timed out",
                "timed_out",
            ),
            (
                "someone@10.0.0.2: Permission denied (publickey).",
                "not_accepted",
            ),
            ("", "no_answer"),
        ] {
            assert_eq!(reason(said), code);
        }
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn a_server_that_cannot_be_reached_is_told() {
        let id = Uuid::new_v4();
        let desk = SshDesk::open("http://127.0.0.1:1", id, id, "ollama", "demo").await;
        // A computer without ssh cannot even begin.
        let Ok(mut desk) = desk else { return };
        let away = desk.met().await.unwrap_err();
        println!("{away}");
    }
}
