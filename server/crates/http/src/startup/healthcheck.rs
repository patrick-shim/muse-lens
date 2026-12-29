//! The question whether a running service is well, asked by another process of the same program.
use super::*;

pub(super) async fn healthcheck(address: &str, port: u16, origin: &str) -> Result<()> {
    let host =
        url::Url::parse(origin).map_err(|_| Error::invalid("The health origin is invalid."))?;
    let authority = boundary::authority(&host)?;
    let address = if address == "0.0.0.0" {
        "127.0.0.1"
    } else if address == "::" {
        "::1"
    } else {
        address
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut stream = tokio::net::TcpStream::connect((address, port))
            .await
            .map_err(|_| Error::unavailable("The local service is unavailable."))?;
        stream
            .write_all(
                format!("GET /readyz HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .await
            .map_err(|_| Error::unavailable("The health request could not be sent."))?;
        let mut status = Vec::with_capacity(128);
        loop {
            if status.len() == 128 {
                return Err(Error::unavailable(
                    "The health response status exceeds its bound.",
                ));
            }
            let byte = stream
                .read_u8()
                .await
                .map_err(|_| Error::unavailable("The health response could not be read."))?;
            status.push(byte);
            if status.ends_with(b"\r\n") {
                break;
            }
        }
        if !status.starts_with(b"HTTP/1.1 200 ") {
            return Err(Error::unavailable("The service is not ready."));
        }
        Ok(())
    })
    .await
    .map_err(|_| Error::unavailable("The health request timed out."))?
}
