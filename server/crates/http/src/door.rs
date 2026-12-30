//! The one port that everybody knocks at. It takes encrypted and plain connections, told apart by
//! their first byte, and hands on what they say to the gateway behind it.
//!
//! So the address, the port and the firewall stay as they are while the apps change over, and an
//! app that went back to an older version still gets in.
mod key;
pub use key::ServerKey;

use muselens_core::{Error, Result, setup::settings::DoorSettings};
use std::{future::Future, net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt, copy, split},
    net::{TcpListener, TcpStream},
    task::JoinSet,
};
use tokio_rustls::{TlsAcceptor, rustls::ServerConfig};

/// What a TLS connection begins with, and no HTTP request.
const TLS: u8 = 0x16;
/// A browser opens connections ahead that say nothing for a while.
const SILENT: Duration = Duration::from_secs(20);
const HANDSHAKE: Duration = Duration::from_secs(10);
const REACH: Duration = Duration::from_secs(5);
/// A visitor who is still there closes its side at once after the gateway did. One that left the
/// network never does.
const GOODBYE: Duration = Duration::from_secs(5);
/// Uploads and pages that are under way when the server stops. The gateway ends them before.
const LAST: Duration = Duration::from_secs(12 * 60);

pub struct Door {
    listener: TcpListener,
    leads_to: SocketAddr,
    encrypted: Option<TlsAcceptor>,
}
impl Door {
    /// `key`: without one only plain connections get in.
    pub async fn open(settings: &DoorSettings, key: Option<&ServerKey>) -> Result<Self> {
        let listener = TcpListener::bind(settings.listens_at)
            .await
            .map_err(|_| Error::unavailable("The address of the server could not be opened."))?;
        Ok(Self {
            listener,
            leads_to: settings.leads_to,
            encrypted: key.map(|key| TlsAcceptor::from(Arc::<ServerConfig>::clone(&key.config))),
        })
    }
    /// Lets everybody in until `stop`, and waits for those who are inside then.
    pub async fn serve(self, stop: impl Future<Output = ()> + Send) {
        let mut inside = JoinSet::new();
        tokio::pin!(stop);
        loop {
            tokio::select! {
                () = &mut stop => break,
                Some(_) = inside.join_next() => {}
                came = self.listener.accept() => match came {
                    Ok((visitor, from)) => {
                        inside.spawn(let_in(visitor, from, self.leads_to, self.encrypted.clone()));
                    }
                    Err(_) => {
                        // As when no file can be opened any more. It passes.
                        tracing::warn!(event = "door_stuck");
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                },
            }
        }
        drop(self.listener);
        let all_left = async { while inside.join_next().await.is_some() {} };
        let _ = tokio::time::timeout(LAST, all_left).await;
    }
}

/// Whoever hangs up in the middle did so for a reason that this program cannot know. Nothing is
/// told of it, as it was not before.
async fn let_in(
    visitor: TcpStream,
    from: SocketAddr,
    leads_to: SocketAddr,
    encrypted: Option<TlsAcceptor>,
) -> Option<()> {
    let _ = visitor.set_nodelay(true);
    let to = visitor.local_addr().ok()?;
    let mut first = [0];
    let said = tokio::time::timeout(SILENT, visitor.peek(&mut first)).await;
    if said.ok()?.ok()? == 0 {
        return None;
    }
    match encrypted {
        Some(encrypted) if first[0] == TLS => {
            let greeted = tokio::time::timeout(HANDSHAKE, encrypted.accept(visitor)).await;
            hand_on(greeted.ok()?.ok()?, from, to, leads_to).await
        }
        _ => hand_on(visitor, from, to, leads_to).await,
    }
}
async fn hand_on(
    visitor: impl AsyncRead + AsyncWrite,
    from: SocketAddr,
    to: SocketAddr,
    leads_to: SocketAddr,
) -> Option<()> {
    let gateway = tokio::time::timeout(REACH, TcpStream::connect(leads_to)).await;
    let mut gateway = gateway.ok()?.ok()?;
    let _ = gateway.set_nodelay(true);
    // The gateway decides by the address of the visitor, not by that of this program.
    gateway.write_all(origin(from, to).as_bytes()).await.ok()?;
    let (mut asks, mut hears) = split(visitor);
    let (mut answers, mut told) = gateway.split();
    let asking = async {
        copy(&mut asks, &mut told).await?;
        told.shutdown().await
    };
    tokio::pin!(asking);
    let asked = {
        let answered = copy(&mut answers, &mut hears);
        tokio::pin!(answered);
        tokio::select! {
            ended = &mut asking => {
                ended.ok()?;
                answered.await.ok()?;
                true
            }
            ended = &mut answered => {
                ended.ok()?;
                false
            }
        }
    };
    let goodbye = async {
        hears.shutdown().await?;
        if asked { Ok(()) } else { asking.await }
    };
    tokio::time::timeout(GOODBYE, goodbye).await.ok()?.ok()
}
/// The first line of the PROXY protocol, version 1.
fn origin(from: SocketAddr, to: SocketAddr) -> String {
    let kind = if from.is_ipv4() { "TCP4" } else { "TCP6" };
    format!(
        "PROXY {kind} {} {} {} {}\r\n",
        from.ip(),
        to.ip(),
        from.port(),
        to.port()
    )
}

#[cfg(test)]
mod tests;
