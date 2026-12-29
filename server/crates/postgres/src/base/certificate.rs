//! When the certificates of the database connection end. After that no new connection is
//! possible, and the owner has to put a new certificate in place before.
use crate::base::connection::DatabasePolicy;
use chrono::{DateTime, Utc};
use muselens_core::{Error, Result};
use std::{io, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use tokio_rustls::{
    TlsConnector,
    rustls::{
        CertificateError, ClientConfig, Error as TlsError, RootCertStore,
        crypto::ring,
        pki_types::{CertificateDer, ServerName, pem::PemObject},
    },
};
use x509_cert::{Certificate, der::Decode};

const ANSWER: Duration = Duration::from_secs(10);
/// PostgreSQL's request to go on with TLS.
const TLS_REQUEST: [u8; 8] = [0, 0, 0, 8, 0x04, 0xd2, 0x16, 0x2f];

fn end(certificate: &Certificate) -> DateTime<Utc> {
    certificate
        .tbs_certificate
        .validity
        .not_after
        .to_system_time()
        .into()
}

/// The earliest end of the certificates that the database shows and of the trusted one that
/// issued them. The server itself connects even when the trusted one has ended, but the tools
/// of PostgreSQL, such as the backup, do not. Others in the trust file do not matter: both the
/// old and the new one are there while they are changed. Nothing but the greeting is sent.
pub async fn ends(policy: &DatabasePolicy) -> Result<DateTime<Utc>> {
    let trusted = tokio::fs::read(&policy.ca_file)
        .await
        .map_err(|_| Error::unavailable("The database trust file could not be read."))?;
    let trusted = CertificateDer::pem_slice_iter(&trusted)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| Error::invalid("The database trust file is not a certificate."))?;
    tokio::time::timeout(ANSWER, shown(policy, &trusted))
        .await
        .map_err(|_| Error::unavailable("The database did not answer in time."))?
}

fn read(certificates: &[CertificateDer<'_>]) -> Result<Vec<Certificate>> {
    certificates
        .iter()
        .map(|bytes| Certificate::from_der(bytes))
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| Error::invalid("A database certificate could not be read."))
}

async fn shown(
    policy: &DatabasePolicy,
    trusted: &[CertificateDer<'static>],
) -> Result<DateTime<Utc>> {
    let mut roots = RootCertStore::empty();
    for certificate in trusted {
        roots
            .add(certificate.clone())
            .map_err(|_| Error::invalid("The database trust file is not a certificate."))?;
    }
    let config = ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|_| Error::internal("TLS could not be prepared."))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = ServerName::try_from(policy.host.clone())
        .map_err(|_| Error::invalid("The database host has no valid name."))?;
    let away = |_: io::Error| Error::unavailable("The database could not be reached.");
    let mut stream = TcpStream::connect((policy.host.as_str(), policy.port))
        .await
        .map_err(away)?;
    stream.write_all(&TLS_REQUEST).await.map_err(away)?;
    if stream.read_u8().await.map_err(away)? != b'S' {
        return Err(Error::conflict("The database does not offer TLS."));
    }
    let connected = TlsConnector::from(Arc::new(config))
        .connect(name, stream)
        .await;
    let stream = match connected {
        Ok(stream) => stream,
        Err(error) => return ended(&error).ok_or_else(|| away(error)),
    };
    let chain = read(stream.get_ref().1.peer_certificates().unwrap_or_default())?;
    let issued = |root: &Certificate| {
        chain
            .iter()
            .any(|shown| shown.tbs_certificate.issuer == root.tbs_certificate.subject)
    };
    // A renewed root can keep its name. The one that lasts longest counts.
    let root = read(trusted)?
        .iter()
        .filter(|root| issued(root))
        .map(end)
        .max();
    chain
        .iter()
        .map(end)
        .chain(root)
        .min()
        .ok_or_else(|| Error::invalid("The database shows no certificate."))
}

/// The end of a certificate that was refused because it has ended.
fn ended(error: &io::Error) -> Option<DateTime<Utc>> {
    match error.get_ref()?.downcast_ref::<TlsError>()? {
        TlsError::InvalidCertificate(CertificateError::ExpiredContext { not_after, .. }) => {
            DateTime::from_timestamp(i64::try_from(not_after.as_secs()).ok()?, 0)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::Path, process::Command};
    use tokio_rustls::{
        TlsAcceptor,
        rustls::{ServerConfig, pki_types::PrivateKeyDer},
    };

    fn openssl(folder: &Path, arguments: &str) {
        let done = Command::new("openssl")
            .args(arguments.split(' '))
            .current_dir(folder)
            .output()
            .unwrap();
        assert!(
            done.status.success(),
            "{}",
            String::from_utf8_lossy(&done.stderr)
        );
    }

    /// A database that knows only how to begin TLS, with a trust file of `trusted` days and a
    /// certificate that ends at `until`.
    async fn database(folder: &Path, trusted: u32, until: &str) -> DatabasePolicy {
        openssl(
            folder,
            &format!(
                "req -x509 -newkey rsa:2048 -noenc -days {trusted} -subj /CN=trust -keyout ca.key -out ca.crt"
            ),
        );
        openssl(
            folder,
            "req -new -newkey rsa:2048 -noenc -subj /CN=localhost -addext subjectAltName=DNS:localhost -keyout key -out csr",
        );
        std::fs::write(folder.join("index"), "").unwrap();
        std::fs::write(
            folder.join("ca.cnf"),
            "[ca]\ndefault_ca=c\n[c]\ndatabase=index\nnew_certs_dir=.\nrand_serial=yes\ndefault_md=sha256\npolicy=p\ncopy_extensions=copy\nx509_extensions=x\n[p]\ncommonName=supplied\n[x]\nbasicConstraints=CA:FALSE\n",
        )
        .unwrap();
        openssl(
            folder,
            &format!(
                "ca -batch -notext -config ca.cnf -cert ca.crt -keyfile ca.key -in csr -out crt -startdate 20200101000000Z -enddate {until}"
            ),
        );
        let config = ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from_pem_file(folder.join("crt")).unwrap()],
                PrivateKeyDer::from_pem_file(folder.join("key")).unwrap(),
            )
            .unwrap();
        let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 8];
            stream.read_exact(&mut request).await.unwrap();
            assert_eq!(request, TLS_REQUEST);
            stream.write_all(b"S").await.unwrap();
            if let Ok(mut stream) = TlsAcceptor::from(Arc::new(config)).accept(stream).await {
                let _ = stream.read_u8().await;
            }
        });
        DatabasePolicy {
            host: "localhost".into(),
            port,
            ca_file: folder.join("ca.crt"),
            ..DatabasePolicy::default()
        }
    }

    fn day(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }

    #[tokio::test]
    async fn the_certificate_that_the_database_shows_has_an_end() {
        let folder = tempfile::tempdir().unwrap();
        let policy = database(folder.path(), 36_500, "20491231000000Z").await;
        assert_eq!(ends(&policy).await.unwrap(), day("2049-12-31T00:00:00Z"));
    }

    #[tokio::test]
    async fn another_trusted_certificate_does_not_matter() {
        let folder = tempfile::tempdir().unwrap();
        let policy = database(folder.path(), 36_500, "20491231000000Z").await;
        openssl(
            folder.path(),
            "req -x509 -newkey rsa:2048 -noenc -days 3 -subj /CN=old -keyout old.key -out old.crt",
        );
        let both = ["old.crt", "ca.crt"]
            .map(|name| std::fs::read_to_string(folder.path().join(name)).unwrap());
        std::fs::write(&policy.ca_file, both.concat()).unwrap();
        assert_eq!(ends(&policy).await.unwrap(), day("2049-12-31T00:00:00Z"));
    }

    #[tokio::test]
    async fn the_trusted_issuer_that_ends_earlier_counts() {
        let folder = tempfile::tempdir().unwrap();
        let policy = database(folder.path(), 3, "20491231000000Z").await;
        let left = ends(&policy).await.unwrap() - Utc::now();
        assert!((2..=3).contains(&left.num_days()), "{left}");
    }

    #[tokio::test]
    async fn a_certificate_that_has_ended_is_no_unreachable_database() {
        let folder = tempfile::tempdir().unwrap();
        let policy = database(folder.path(), 36_500, "20210101000000Z").await;
        assert_eq!(ends(&policy).await.unwrap(), day("2021-01-01T00:00:00Z"));
    }

    #[tokio::test]
    async fn an_absent_database_tells_no_end() {
        let folder = tempfile::tempdir().unwrap();
        let mut policy = database(folder.path(), 30, "20491231000000Z").await;
        policy.port = 1;
        assert!(ends(&policy).await.is_err());
    }
}
