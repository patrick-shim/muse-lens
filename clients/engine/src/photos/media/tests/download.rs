//! Taking the bytes of a photo.
use super::*;

#[tokio::test]
async fn photo_failures_keep_transient_connections_distinct_from_unavailable_originals() {
    use crate::{
        test_http::{Peer, Reply, claim},
        waiting::cancellation::Cancellation,
    };
    use std::os::unix::fs::PermissionsExt;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };
    let root = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in("/private/tmp")
        .unwrap();
    let path = root.path().canonicalize().unwrap();
    let staging = path.join("staging");
    let journal = Arc::new(Journal::open(path.join("journal.json")).unwrap());
    let job = claim(Uuid::new_v4());
    journal
        .begin(
            job.campaign_id,
            Some(job.profile.username.clone()),
            &"a".repeat(64),
        )
        .unwrap();
    journal
        .checkpoint(
            job.campaign_id,
            job.job_id,
            job.run_id,
            job.lease_expires_at.utc(),
        )
        .unwrap();
    let api = Peer::start(
        vec![Reply::Json(
            200,
            json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
        )],
        Uuid::new_v4(),
    )
    .await;
    let mut lease = Lease::start(
        api.client.clone(),
        job,
        journal,
        Cancellation::default(),
        0,
        0.0,
        0.0,
    )
    .await
    .unwrap();
    for (query,reply,expected) in [
        ("",Some(b"HTTP/1.1 404 Missing\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".as_slice()),Kind::Download),
        ("",Some(b"HTTP/1.1 503 Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".as_slice()),Kind::Service),
        ("",Some(b"HTTP/1.1 429 Limit\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".as_slice()),Kind::RateLimited),
        ("",Some(b"HTTP/1.1 403 Restricted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".as_slice()),Kind::Restriction),
        ("?oe=5",Some(b"HTTP/1.1 403 Expired\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".as_slice()),Kind::Restriction),
        ("",Some(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 4\r\nConnection: close\r\n\r\noops".as_slice()),Kind::Download),
        ("",None,Kind::Transport),
    ] {
        let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();
        let downloader=Downloader::loopback(listener.local_addr().unwrap());
        let server=tokio::spawn(async move {
            let(stream,_)=listener.accept().await.unwrap();
            let mut read=BufReader::new(stream);
            loop { let mut line=String::new();read.read_line(&mut line).await.unwrap();if line=="\r\n" {break;} }
            if let Some(reply)=reply {read.get_mut().write_all(reply).await.unwrap();}
        });
        let mut settings=Settings::fixture();settings.download_retries=u32::from(!query.is_empty());settings.download=1.0;
        let error=downloader.fetch(&format!("https://fixture.cdninstagram.com/photo{query}"),"fixture-agent",&staging,&settings,&lease).await.err().unwrap();
        assert_eq!(error.kind,expected);
        assert_eq!(error.is_expired_photo_address(),!query.is_empty());
        assert_eq!(crate::instagram::browser::workflow::permanent_skip(&error).is_some(),expected==Kind::Download);
        server.await.unwrap();
    }
    lease.stop().await.unwrap();
    assert_eq!(api.finish().await.len(), 1);
    assert!(fs::read_dir(staging).unwrap().next().is_none());
}

#[test]
fn an_address_is_expired_only_when_it_says_so() {
    let now = DateTime::from_timestamp(0x6950_0000, 0).unwrap();
    for (query, expired) in [
        ("?oe=694FFFFF", true),
        ("?stp=x&oe=694fffff&_nc_sid=1", true),
        ("?oe=69500000", false),
        ("?oe=6A000000", false),
        ("?oe=soon", false),
        ("?oe=", false),
        ("?eo=1", false),
        ("", false),
    ] {
        let address = cdn(&format!("https://fixture.cdninstagram.com/photo{query}")).unwrap();
        assert_eq!(address_expired(&address, now), expired, "{query}");
    }
}

#[tokio::test]
async fn request_pacing_applies_to_each_photo_attempt_outside_download_timeout() {
    use crate::{
        test_http::{Peer, Reply, claim},
        waiting::cancellation::Cancellation,
    };
    use std::os::unix::fs::PermissionsExt;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };
    let root = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in("/private/tmp")
        .unwrap();
    let path = root.path().canonicalize().unwrap();
    let staging = path.join("staging");
    let journal = Arc::new(Journal::open(path.join("journal.json")).unwrap());
    let job = claim(Uuid::new_v4());
    journal
        .begin(
            job.campaign_id,
            Some(job.profile.username.clone()),
            &"a".repeat(64),
        )
        .unwrap();
    journal
        .checkpoint(
            job.campaign_id,
            job.job_id,
            job.run_id,
            job.lease_expires_at.utc(),
        )
        .unwrap();
    let api = Peer::start(
        vec![Reply::Json(
            200,
            json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
        )],
        Uuid::new_v4(),
    )
    .await;
    let mut lease = Lease::start(
        api.client.clone(),
        job,
        journal,
        Cancellation::default(),
        0,
        0.0,
        0.0,
    )
    .await
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let downloader = Downloader::loopback(listener.local_addr().unwrap());
    let times = Arc::new(std::sync::Mutex::new(Vec::new()));
    let captured = times.clone();
    let started = Instant::now();
    let server = tokio::spawn(async move {
        for attempt in 0..2 {
            let (stream, _) = listener.accept().await.unwrap();
            captured.lock().unwrap().push(Instant::now());
            let mut read = BufReader::new(stream);
            loop {
                let mut line = String::new();
                read.read_line(&mut line).await.unwrap();
                if line == "\r\n" {
                    break;
                }
            }
            let reply = if attempt == 0 {
                b"HTTP/1.1 503 Retry\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".as_slice()
            } else {
                b"HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: 7\r\nConnection: close\r\n\r\n\xff\xd8\xffpace".as_slice()
            };
            read.get_mut().write_all(reply).await.unwrap();
        }
    });
    let mut settings = Settings::fixture();
    settings.action_pacing = crate::pace::pacing::ActionPacing::fixed(Duration::from_millis(100));
    settings.download = 0.05;
    settings.download_retries = 1;
    let fetched = downloader
        .fetch(
            "https://fixture.cdninstagram.com/photo",
            "fixture-agent",
            &staging,
            &settings,
            &lease,
        )
        .await
        .unwrap();
    fetched.verify().unwrap();
    drop(fetched);
    server.await.unwrap();
    let times = times.lock().unwrap().clone();
    assert_eq!(times.len(), 2);
    assert!(times[0].saturating_duration_since(started) >= Duration::from_millis(100));
    assert!(times[1].saturating_duration_since(times[0]) >= Duration::from_millis(100));
    lease.stop().await.unwrap();
    assert_eq!(api.finish().await.len(), 1);
    assert!(fs::read_dir(staging).unwrap().next().is_none());
}

#[tokio::test]
async fn no_photo_is_requested_during_a_wait_of_the_shared_pace() {
    use crate::{
        test_http::{Peer, Reply, claim},
        waiting::cancellation::Cancellation,
    };
    use std::os::unix::fs::PermissionsExt;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };
    let root = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in("/private/tmp")
        .unwrap();
    let path = root.path().canonicalize().unwrap();
    let staging = path.join("staging");
    let journal = Arc::new(Journal::open(path.join("journal.json")).unwrap());
    let job = claim(Uuid::new_v4());
    journal
        .begin(
            job.campaign_id,
            Some(job.profile.username.clone()),
            &"a".repeat(64),
        )
        .unwrap();
    journal
        .checkpoint(
            job.campaign_id,
            job.job_id,
            job.run_id,
            job.lease_expires_at.utc(),
        )
        .unwrap();
    let api = Peer::start(
        vec![Reply::Json(
            200,
            json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
        )],
        Uuid::new_v4(),
    )
    .await;
    let mut lease = Lease::start(
        api.client.clone(),
        job,
        journal,
        Cancellation::default(),
        0,
        0.0,
        0.0,
    )
    .await
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let downloader = Downloader::loopback(listener.local_addr().unwrap());
    let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = requests.clone();
    let server = tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let mut read = BufReader::new(stream);
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            loop {
                let mut line = String::new();
                read.read_line(&mut line).await.unwrap();
                if line == "\r\n" {
                    break;
                }
            }
            let reply = b"HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: 7\r\nConnection: close\r\n\r\n\xff\xd8\xffpace";
            read.get_mut().write_all(reply).await.unwrap();
        }
    });
    let fixture = crate::pace::permits::tests::Fixture::new();
    let pace = fixture.hurried();
    let mut settings = Settings::fixture();
    settings.download_retries = 3;
    settings.action_pacing = crate::pace::pacing::ActionPacing::shared(pace.clone(), false);
    let fetch = || {
        downloader.fetch(
            "https://fixture.cdninstagram.com/photo",
            "fixture-agent",
            &staging,
            &settings,
            &lease,
        )
    };
    fetch().await.unwrap();
    // Another photo of the same page needs no question.
    fetch().await.unwrap();
    assert_eq!(fixture.rules().asked.len(), 1);
    pace.rate_limited(None, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(fetch().await.err().unwrap().kind, Kind::PaceWait);
    assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), 2);
    fixture.rules().later += 28_801;
    fetch().await.unwrap();
    assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), 3);
    server.abort();
    lease.stop().await.unwrap();
    api.finish().await;
}

#[tokio::test]
async fn campaign_downloader_reuses_connections_without_sharing_credentials_or_cookies() {
    use crate::{
        test_http::{Peer, Reply, claim},
        waiting::cancellation::Cancellation,
    };
    use std::os::unix::fs::PermissionsExt;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };

    let root = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in("/private/tmp")
        .unwrap();
    let path = root.path().canonicalize().unwrap();
    let staging = path.join("staging");
    let journal = Arc::new(Journal::open(path.join("journal.json")).unwrap());
    let job = claim(Uuid::new_v4());
    journal
        .begin(
            job.campaign_id,
            Some(job.profile.username.clone()),
            &"a".repeat(64),
        )
        .unwrap();
    journal
        .checkpoint(
            job.campaign_id,
            job.job_id,
            job.run_id,
            job.lease_expires_at.utc(),
        )
        .unwrap();
    let api = Peer::start(
        vec![Reply::Json(
            200,
            json!({"cancel_requested":false,"lease_expires_at":job.lease_expires_at}),
        )],
        Uuid::new_v4(),
    )
    .await;
    let mut lease = Lease::start(
        api.client.clone(),
        job,
        journal,
        Cancellation::default(),
        0,
        0.0,
        0.0,
    )
    .await
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        // The first two acquisitions must arrive on one socket. A distinct
        // campaign transport must establish its own socket for the third.
        for requests in [vec!["/first", "/second"], vec!["/isolated"]] {
            let (stream, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut reader = BufReader::new(stream);
            for path in requests {
                let mut line = String::new();
                tokio::time::timeout(Duration::from_secs(5), reader.read_line(&mut line))
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(line, format!("GET {path} HTTP/1.1\r\n"));
                let mut headers = std::collections::BTreeMap::new();
                loop {
                    line.clear();
                    tokio::time::timeout(Duration::from_secs(5), reader.read_line(&mut line))
                        .await
                        .unwrap()
                        .unwrap();
                    assert!(!line.is_empty() && line.len() <= 16_384);
                    if line == "\r\n" {
                        break;
                    }
                    let (name, value) = line.split_once(':').unwrap();
                    assert!(
                        headers
                            .insert(name.to_ascii_lowercase(), value.trim().to_owned())
                            .is_none()
                    );
                }
                for absent in [
                    "authorization",
                    "proxy-authorization",
                    "cookie",
                    "idempotency-key",
                ] {
                    assert!(!headers.contains_key(absent));
                }
                assert_eq!(headers["user-agent"], "isolated-cdn-fixture");
                assert_eq!(headers["referer"], "https://www.instagram.com/");
                assert_eq!(headers["accept-encoding"], "identity");
                reader.get_mut().write_all(b"HTTP/1.1 200 Fixture\r\nContent-Type: image/jpeg\r\nContent-Length: 7\r\nSet-Cookie: ignored=fixture; Path=/\r\nConnection: keep-alive\r\n\r\n\xff\xd8\xffpool").await.unwrap();
            }
        }
    });
    let downloader = Downloader::loopback(address);
    let isolated = Downloader::loopback(address);
    let settings = Settings::fixture();
    for (downloader, path) in [
        (&downloader, "first"),
        (&downloader, "second"),
        (&isolated, "isolated"),
    ] {
        let fetched = downloader
            .fetch(
                &format!("https://fixture.cdninstagram.com/{path}"),
                "isolated-cdn-fixture",
                &staging,
                &settings,
                &lease,
            )
            .await
            .unwrap();
        fetched.verify().unwrap();
        assert_eq!(fetched.bytes.as_slice(), b"\xff\xd8\xffpool");
        assert_eq!(fetched.identity.byte_size, 7);
        assert_eq!(fetched.host, "fixture.cdninstagram.com");
        assert_eq!(fetched.source_path, format!("/{path}"));
        drop(fetched);
    }
    server.await.unwrap();
    lease.stop().await.unwrap();
    assert!(fs::read_dir(staging).unwrap().next().is_none());
    assert_eq!(api.finish().await.len(), 1);
}
