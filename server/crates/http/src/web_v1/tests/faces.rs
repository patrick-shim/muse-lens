//! The picture of each profile, which every computer shows the same.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use muselens_core::contracts::web::Face;

/// One that can be drawn.
pub(super) fn photo() -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_fn(360, 480, |x, y| image::Rgb([x as u8, y as u8, 90]))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

pub(super) fn chosen() -> Result<Faces> {
    Ok(Faces {
        faces: vec![Face {
            username: "sample.account".into(),
            photo: 10,
            sha256: hash_bytes(&photo())?.sha256,
        }],
    })
}

#[tokio::test]
async fn an_app_is_given_the_faces_of_the_profiles_and_a_photo_is_read_once_for_all() {
    let root = tempfile::tempdir().unwrap();
    let archive = Uuid::new_v4();
    let there = root.path().join("fixture/face.png");
    std::fs::write(root.path().join(ARCHIVE_SENTINEL), archive.to_string()).unwrap();
    std::fs::create_dir(root.path().join("fixture")).unwrap();
    std::fs::write(root.path().join("fixture/photo.jpg"), PHOTO).unwrap();
    std::fs::write(&there, photo()).unwrap();
    let router = |originals| {
        let fake = Arc::new(Fake::default());
        library_router(AppLibrary {
            agents: fake.clone(),
            library: fake.clone(),
            captions: fake.clone(),
            board: Arc::new(NoBoard),
            health: fake,
            updates: Updates::default(),
            originals,
            faces: FacesDrawn::default(),
        })
    };
    let with_archive = router(Some(Originals::new(FilesystemArchive {
        staging_root: root.path().into(),
        archive_root: root.path().into(),
        archive_uuid: archive,
        require_mount: false,
    })));
    let (list, pictures) = ("/api/v1/faces", "/api/v1/faces/pictures");
    let ask = async |body: &str| from_app(&with_archive, "POST", pictures, true, body).await;
    assert_eq!(from_app(&with_archive, "GET", list, false, "").await.0, 401);
    let one = r#"{"photos":[10]}"#;
    assert_eq!(
        from_app(&with_archive, "POST", pictures, false, one)
            .await
            .0,
        401
    );
    let sha256 = hash_bytes(&photo()).unwrap().sha256;
    assert_eq!(
        from_app(&with_archive, "GET", list, true, "").await,
        (
            200,
            json!({"faces":[{"username":"sample.account","photo":10,"sha256":sha256}]})
        )
    );
    for wrong in [
        "{}",
        r#"{"photos":[]}"#,
        r#"{"photos":[1,2,3,4,5,6,7,8,9]}"#,
        r#"{"photos":["10"]}"#,
        r#"{"photos":[10],"size":9}"#,
    ] {
        assert_eq!(ask(wrong).await.0, 422, "{wrong}");
    }
    // One is no picture, one changed in the archive and one is not known. They keep no other.
    let (status, answer) = ask(r#"{"photos":[7,8,9,10]}"#).await;
    assert_eq!((status, &answer["pictures"][0]["photo"]), (200, &json!(10)));
    assert_eq!(answer["pictures"].as_array().unwrap().len(), 1);
    let jpeg = STANDARD
        .decode(answer["pictures"][0]["jpeg"].as_str().unwrap())
        .unwrap();
    let drawn = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg).unwrap();
    assert_eq!((drawn.width(), drawn.height()), (180, 240));
    // The archive is not read for it again.
    std::fs::remove_file(there).unwrap();
    assert_eq!(ask(one).await.1, answer);
    // An archive that is away has not lost its photos.
    std::fs::write(root.path().join(ARCHIVE_SENTINEL), "other").unwrap();
    assert_eq!(ask(r#"{"photos":[7]}"#).await.0, 503);
    let without = router(None);
    assert_eq!(from_app(&without, "GET", list, true, "").await.0, 503);
    assert_eq!(from_app(&without, "POST", pictures, true, one).await.0, 503);
}
