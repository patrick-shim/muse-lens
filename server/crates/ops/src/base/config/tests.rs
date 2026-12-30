use super::*;
#[test]
fn postgres_clients_accept_only_explicit_named_networks() {
    assert_eq!(client_network(&BTreeMap::new()).unwrap(), "bridge");
    for network in ["muselens-test-24d13333", "muselens_database"] {
        assert_eq!(
            client_network(&BTreeMap::from([(
                "MUSELENS_POSTGRES_CLIENT_NETWORK".to_owned(),
                network.to_owned()
            )]))
            .unwrap(),
            network
        );
    }
    for network in [
        "",
        "host",
        "none",
        "container",
        "container:target",
        "--privileged",
        "unsafe network",
        "../socket",
    ] {
        assert!(
            client_network(&BTreeMap::from([(
                "MUSELENS_POSTGRES_CLIENT_NETWORK".to_owned(),
                network.to_owned()
            )]))
            .is_err()
        );
    }
}
#[test]
fn environment_rejects_ambiguous_or_unsafe_input_without_echo() {
    for payload in [
        b"MUSELENS_IMAGE_TAG=first\nMUSELENS_IMAGE_TAG=second".as_slice(),
        b"PASSWORD=private-marker",
        b"MUSELENS_IMAGE_TAG=$(private-marker)",
        b"MUSELENS_IMAGE_TAG=`private-marker`",
    ] {
        let error = parse_environment(payload).unwrap_err().to_string();
        assert!(!error.contains("private-marker"));
    }
}

#[test]
fn releases_come_from_one_plain_https_address_or_a_folder() {
    let read = |address: &str| {
        releases_from(&BTreeMap::from([(
            "MUSELENS_RELEASES_ADDRESS".to_owned(),
            address.to_owned(),
        )]))
    };
    let ReleasesFrom::GitHub(own) = releases_from(&BTreeMap::new()).unwrap() else {
        panic!("a folder");
    };
    assert!(own.ends_with(muselens_core::PRODUCT_REPOSITORY));
    assert_eq!(read(&own).unwrap(), ReleasesFrom::GitHub(own));
    let other = "https://git.example.com:8443/api/v3/repos/someone/photos";
    assert_eq!(read(other).unwrap(), ReleasesFrom::GitHub(other.into()));
    assert_eq!(
        read("file:///srv/muse%20lens/releases").unwrap(),
        ReleasesFrom::Folder("/srv/muse lens/releases".into())
    );
    for address in [
        "",
        "http://git.example.com/repos/someone/photos",
        "https://git.example.com",
        "https://git.example.com/repos/someone/photos/",
        "https://git.example.com/repos/../photos",
        "https://name:secret@git.example.com/repos/someone/photos",
        "https://git.example.com/repos/someone/photos?token=secret",
        "https://git.example.com/repos/someone/photos#part",
        "someone/photos",
        "/srv/releases",
        "file:///",
        "file://nas.example.com/releases",
        "file:///srv/../releases",
    ] {
        let problem = read(address).unwrap_err().to_string();
        assert!(!problem.contains("secret"), "{address}");
    }
}

#[test]
fn trusted_edge_accepts_one_unicast_ip_only() {
    assert!(
        trusted_edge_address(&BTreeMap::new())
            .unwrap_err()
            .to_string()
            .contains("MUSELENS_TRUSTED_EDGE_ADDRESS")
    );
    for address in ["192.168.80.26", "172.16.4.9", "192.168.1.2"] {
        assert_eq!(
            trusted_edge_address(&BTreeMap::from([(
                "MUSELENS_TRUSTED_EDGE_ADDRESS".to_owned(),
                address.to_owned()
            )]))
            .unwrap(),
            address.parse::<Ipv4Addr>().unwrap()
        );
    }
    for address in [
        "",
        "edge.internal",
        "192.168.80.0/24",
        "192.168.80.25,192.168.80.26",
        "0.0.0.0",
        "127.0.0.1",
        "169.254.10.2",
        "224.0.0.1",
        "255.255.255.255",
        "1.1.1.1",
        "2001:db8::25",
    ] {
        assert!(
            trusted_edge_address(&BTreeMap::from([(
                "MUSELENS_TRUSTED_EDGE_ADDRESS".to_owned(),
                address.to_owned()
            )]))
            .is_err()
        );
    }
}

#[test]
fn stop_grace_periods_are_bounded_compose_durations() {
    for (value, expected) in [("1s", 1), ("120s", 120), ("2m", 120), ("60m", 3_600)] {
        assert_eq!(
            compose_duration_seconds(
                &BTreeMap::from([("TEST".to_owned(), value.to_owned())]),
                "TEST",
                "1s"
            )
            .unwrap(),
            expected
        );
    }
    for value in ["", "0s", "1", "1h", "1.5m", " 2m", "61m", "3601s"] {
        assert!(
            compose_duration_seconds(
                &BTreeMap::from([("TEST".to_owned(), value.to_owned())]),
                "TEST",
                "1s"
            )
            .is_err()
        );
    }
}

#[test]
fn external_images_require_a_tag_and_exact_sha256_digest() {
    assert_eq!(
        immutable_image_reference(DEFAULT_RUST_IMAGE).unwrap(),
        DEFAULT_RUST_IMAGE
    );
    for image in [
        "rust:1.90.0-slim-trixie",
        "rust@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "rust:latest@sha256:short",
        "rust:latest@sha256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "--privileged:latest@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "rust:latest @sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    ] {
        assert!(immutable_image_reference(image).is_err(), "{image}");
    }
}

#[test]
fn the_daily_backup_takes_one_time_of_the_day() {
    let read = |time: &str| {
        let values = parse_environment(format!("MUSELENS_BACKUP_TIME={time}").as_bytes()).unwrap();
        daily_time(&values, "MUSELENS_BACKUP_TIME")
    };
    assert!(daily_time(&BTreeMap::new(), "MUSELENS_BACKUP_TIME").is_ok());
    for time in ["", "03:20", "00:00", "23:59"] {
        assert!(read(time).is_ok(), "{time}");
    }
    for time in [
        "3:20",
        "24:00",
        "03:60",
        "03:20:00",
        "0320",
        "03:20 UTC",
        "+3:20",
        "한:0",
    ] {
        assert!(read(time).is_err(), "{time}");
    }
}
