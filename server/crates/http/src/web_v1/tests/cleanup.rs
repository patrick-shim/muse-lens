//! What the cleanup refuses and asks the library.
use super::*;
use muselens_core::{
    archive::cleanup::Cleanup,
    contracts::cleanup::{DeleteForGood, SamePage, SamePlan, SimilarPage, TrashPage},
};

#[derive(Default)]
struct Tidy(Mutex<Vec<String>>);
impl Tidy {
    fn call(&self, call: String) {
        self.0.lock().unwrap().push(call);
    }
}
#[async_trait]
impl Cleanup for Tidy {
    async fn same(&self, before: Option<i64>, limit: u16) -> Result<SamePage> {
        self.call(format!("same {before:?} {limit}"));
        Ok(SamePage {
            photos: Vec::new(),
            total: 0,
            next_cursor: None,
        })
    }
    async fn same_plan(&self, before: Option<i64>, limit: u16) -> Result<SamePlan> {
        self.call(format!("plan {before:?} {limit}"));
        Ok(muselens_core::archive::cleanup::plan(
            Vec::new(),
            before,
            limit,
        ))
    }
    async fn similar(&self, before: Option<i64>, limit: u16) -> Result<SimilarPage> {
        self.call(format!("similar {before:?} {limit}"));
        Ok(SimilarPage {
            groups: Vec::new(),
            total: 0,
            next_cursor: None,
        })
    }
    async fn keep_one(&self, photo: i64, keep: i64, trash: &[i64], who: &str) -> Result<u64> {
        self.call(format!("keep {photo} {keep} {trash:?} {who}"));
        Ok(trash.len() as u64)
    }
    async fn keep_all(&self, photo: i64, places: &[i64], who: &str) -> Result<()> {
        self.call(format!("all {photo} {places:?} {who}"));
        Ok(())
    }
    async fn not_similar(&self, photos: &[i64]) -> Result<()> {
        self.call(format!("apart {photos:?}"));
        Ok(())
    }
    async fn trash(&self, after: u32, limit: u16) -> Result<TrashPage> {
        self.call(format!("trash {after} {limit}"));
        Ok(TrashPage {
            photos: Vec::new(),
            total: 0,
            bytes: 0,
            next_cursor: None,
        })
    }
    async fn to_trash(&self, photo: i64, place: i64, last: bool, who: &str) -> Result<()> {
        self.call(format!("away {photo} {place} {last} {who}"));
        Err(muselens_core::archive::cleanup::last_place())
    }
    async fn restore(&self, place: i64, who: &str) -> Result<()> {
        self.call(format!("back {place} {who}"));
        Ok(())
    }
    async fn delete_for_good(&self, wanted: &DeleteForGood, who: &str) -> Result<u64> {
        let (places, files, bytes) = (&wanted.places, wanted.files, wanted.bytes);
        self.call(format!("gone {places:?} {files} {bytes} {who}"));
        Ok(files)
    }
}

#[tokio::test]
async fn nothing_moves_without_the_right_to_it_and_a_clear_choice() {
    let library = Arc::new(Tidy::default());
    let router = cleanup_routes().with_state(CleanupState {
        page: state(Arc::new(Fake::default()), 1).0,
        library: library.clone(),
    });
    let calls = || std::mem::take(&mut *library.0.lock().unwrap());
    let nobody = || Sent {
        session: false,
        ..Sent::default()
    };
    for (path, wanted) in [
        ("duplicates/same", "same Some(7) 5"),
        ("duplicates/same/plan", "plan Some(7) 5"),
        ("duplicates/similar", "similar Some(7) 5"),
        ("trash", "trash 7 5"),
    ] {
        let path = format!("/web/v1/{path}");
        let good = format!("{path}?cursor=7&limit=5");
        assert_eq!(send(&router, "GET", &good, nobody(), "").await.0, 401);
        for wrong in [
            "?limit=0",
            "?limit=101",
            "?cursor=x",
            "?limit=5&limit=5",
            "?view=all",
        ] {
            let path = format!("{path}{wrong}");
            assert_eq!(
                send(&router, "GET", &path, Sent::default(), "").await.0,
                422,
                "{path}"
            );
        }
        assert!(calls().is_empty());
        assert_eq!(
            send(&router, "GET", &good, Sent::default(), "").await.0,
            200
        );
        assert_eq!(calls(), [wanted]);
    }
    for (path, body, status, wanted) in [
        (
            "duplicates/same/keep-one",
            json!({"photo":8,"keep":1,"trash":[2,3]}),
            200,
            "keep 8 1 [2, 3] fixture-admin",
        ),
        (
            "duplicates/same/keep-all",
            json!({"photo":8,"places":[2,3]}),
            200,
            "all 8 [2, 3] fixture-admin",
        ),
        (
            "duplicates/similar/dismiss",
            json!({"photos":[2,3]}),
            200,
            "apart [2, 3]",
        ),
        (
            "trash",
            json!({"photo":8,"place":1,"last":false}),
            409,
            "away 8 1 false fixture-admin",
        ),
        (
            "trash/restore",
            json!({"place":1}),
            200,
            "back 1 fixture-admin",
        ),
        (
            "trash/delete",
            json!({"places":[2,3],"files":2,"bytes":9}),
            200,
            "gone [2, 3] 2 9 fixture-admin",
        ),
    ] {
        let path = format!("/web/v1/{path}");
        let ask =
            async |sent, body: &Value| send(&router, "POST", &path, sent, &body.to_string()).await;
        let mut good = body.clone();
        good["request_id"] = json!(REQUEST);
        assert_eq!(ask(nobody(), &good).await.0, 401);
        let sent = Sent {
            csrf: None,
            ..Default::default()
        };
        assert_eq!(ask(sent, &good).await.0, 403);
        assert_eq!(ask(Sent::default(), &body).await.0, 422);
        let mut other = good.clone();
        other["delete"] = json!(true);
        assert_eq!(ask(Sent::default(), &other).await.0, 422);
        // Fewer than it takes for a choice.
        for list in ["trash", "places", "photos"] {
            if good[list].is_array() {
                let mut none = good.clone();
                none[list] = json!([]);
                assert_eq!(ask(Sent::default(), &none).await.0, 422, "{path}");
            }
        }
        assert!(calls().is_empty(), "{path}");
        let (got, answer) = ask(Sent::default(), &good).await;
        assert_eq!(got, status, "{path}");
        if status == 409 {
            assert_eq!(answer["code"], "last_place");
        }
        assert_eq!(calls(), [wanted]);
    }
}
