use super::*;
use desk::{Offer, Photo};
use judge::Verdict;
use muselens_caption_engine::Recipe::{Compact, Original, Pair};
use muselens_core::photos::media::ByteIdentity;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
};

const TEXT: &str = "A person in a red jacket sits on a park bench. The light falls through green leaves onto the stone path.";
const MINUTE: i64 = 60;
const DAY: i64 = 86_400;

/// The server: photos without a caption, and what it was told.
#[derive(Default)]
struct Server {
    open: RefCell<Vec<i64>>,
    /// Judged there already.
    checked: Vec<i64>,
    missing: Vec<i64>,
    /// The connection ends before the answer to a caption.
    breaks: Cell<bool>,
    /// Photos that the owner asked for, with the number of the request.
    asked: BTreeMap<i64, Uuid>,
    taken: RefCell<Vec<i64>>,
    told: RefCell<Vec<(i64, Outcome)>>,
}
struct Session<'a>(&'a Server, i64);
impl Desk for Session<'_> {
    async fn offer(&mut self) -> Result<Option<Offer>> {
        let next = self
            .0
            .open
            .borrow()
            .iter()
            .copied()
            .filter(|id| *id < self.1)
            .max();
        self.1 = next.unwrap_or(0);
        Ok(next.map(|id| Offer {
            id,
            request: self.0.asked.get(&id).copied(),
            captioned: false,
        }))
    }
    async fn take(&mut self, _: Recipe, _: &str, _: &str) -> Result<Taken> {
        let id = self.1;
        if self.0.missing.contains(&id) {
            return Ok(Taken::Unavailable);
        }
        self.0.taken.borrow_mut().push(id);
        let bytes = id.to_string().into_bytes();
        Ok(Taken::Photo(Photo {
            identity: hash_bytes(&bytes)?,
            bytes,
            checked: self.0.checked.contains(&id),
            claimed: Instant::now(),
        }))
    }
    async fn finish(&mut self, outcome: &Outcome) -> Result<CaptionEnd> {
        self.0.told.borrow_mut().push((self.1, outcome.clone()));
        let caption = matches!(outcome, Outcome::Caption(_));
        if caption && self.0.breaks.get() {
            return Err("gone".into());
        }
        if matches!(outcome, Outcome::Refused { .. }) {
            return Ok(CaptionEnd::Rejected);
        }
        self.0.open.borrow_mut().retain(|id| *id != self.1);
        Ok(if caption {
            CaptionEnd::Saved
        } else {
            CaptionEnd::Noted
        })
    }
}

/// Finds nobody in some photos and fails for others.
#[derive(Default)]
struct Eye {
    nobody: Vec<i64>,
    fails: Vec<i64>,
}
impl Judge for Eye {
    fn policy(&self) -> &str {
        "p"
    }
    async fn judge(&self, bytes: &[u8], _: &ByteIdentity) -> Result<Verdict> {
        let id: i64 = std::str::from_utf8(bytes)?.parse()?;
        if self.fails.contains(&id) {
            return Err("detector".into());
        }
        let person = !self.nobody.contains(&id);
        Ok(Verdict {
            person,
            confidence: Some(if person { 0.9 } else { 0.1 }),
        })
    }
}

/// What a computer answers for a photo. Without an entry it writes a caption.
type Answers = BTreeMap<(usize, i64), Failure>;
#[derive(Default)]
struct Machines {
    slots: Vec<usize>,
    away: Vec<usize>,
    answers: Answers,
    asked: Vec<(usize, i64, Recipe)>,
}
impl Writers for Machines {
    fn permitted(&self) -> Vec<Computer> {
        let computer = |slot: &usize| Computer {
            slot: *slot,
            provider: if *slot == HOSTED {
                Provider::Foundry
            } else {
                Provider::Ollama
            },
            wire: "ollama".into(),
            origin: "http://127.0.0.1:11434".into(),
            model: "m".into(),
            digest: format!("digest{slot}"),
            account: "a".into(),
        };
        self.slots.iter().map(computer).collect()
    }
    fn changed(&self) -> bool {
        false
    }
    async fn choose(&mut self, wanted: &[usize]) -> Chosen {
        let here: Vec<_> = self
            .slots
            .iter()
            .filter(|s| !self.away.contains(s))
            .collect();
        match here.iter().find(|s| wanted.contains(s)) {
            Some(slot) => Chosen::Computer(**slot),
            None if here.is_empty() => Chosen::Nobody,
            None => Chosen::Others,
        }
    }
    fn reasons(&self) -> &[String] {
        &[]
    }
    async fn write(
        &mut self,
        slot: usize,
        bytes: &[u8],
        recipe: Recipe,
        watch: Watch<'_>,
    ) -> std::result::Result<(String, Option<u64>), Failure> {
        let id = std::str::from_utf8(bytes).unwrap().parse().unwrap();
        self.asked.push((slot, id, recipe));
        watch("As far as it came");
        match self.answers.get(&(slot, id)) {
            Some(Failure::InvalidCaption(reason)) => Err(Failure::InvalidCaption(reason)),
            Some(Failure::NotSent) => Err(Failure::NotSent),
            Some(_) => Err(Failure::TemporarilyUnavailable),
            None => Ok((TEXT.into(), Some(5))),
        }
    }
    fn completed(&mut self, _: usize, _: u64) {}
    fn failed(&mut self, _: usize) {}
}

struct World {
    server: Server,
    eye: Eye,
    machines: Machines,
    history: History,
    now: Cell<i64>,
    /// The program's own folder, private to its owner on every system.
    own: std::path::PathBuf,
    _temporary: tempfile::TempDir,
}
impl World {
    fn new(open: &[i64], slots: &[usize]) -> Self {
        let temporary = tempfile::tempdir().unwrap();
        let own = temporary.path().canonicalize().unwrap().join("own");
        muselens_client_engine::app::bootstrap::private_directory(&own, true).unwrap();
        let db = rusqlite::Connection::open_in_memory().unwrap();
        Self {
            server: Server {
                open: RefCell::new(open.to_vec()),
                ..Server::default()
            },
            eye: Eye::default(),
            machines: Machines {
                slots: slots.to_vec(),
                ..Machines::default()
            },
            history: History::on(db, Uuid::from_u128(1), Uuid::from_u128(2)).unwrap(),
            now: Cell::new(1_000_000),
            own,
            _temporary: temporary,
        }
    }
    async fn pass(&mut self) -> Result<Done> {
        let mut told = Report::open(&self.own, 0, Some(self.own.join("logs")));
        let now = &self.now;
        Pass {
            desk: Session(&self.server, i64::MAX),
            judge: &self.eye,
            writers: &mut self.machines,
            history: &self.history,
            told: &mut told,
            clock: &|| now.get(),
            stop: &|| false,
            limit: 128,
        }
        .run()
        .await
    }
    async fn passes(&mut self, count: usize) {
        for _ in 0..count {
            self.now.set(self.now.get() + 5 * MINUTE);
            self.pass().await.unwrap();
        }
    }
    fn open(&self) -> Vec<i64> {
        self.server.open.borrow().clone()
    }
    fn report(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.own.join("recent.json")).unwrap()).unwrap()
    }
    fn given_up(&self) -> Vec<(i64, String)> {
        let (list, _) = self.history.given_up(99).unwrap();
        list.into_iter().map(|p| (p.id, p.reason)).collect()
    }
    fn log(&self) -> String {
        let folder = std::fs::read_dir(self.own.join("logs")).unwrap();
        folder
            .map(|f| std::fs::read_to_string(f.unwrap().path()).unwrap())
            .collect()
    }
}
const LONG: Failure = Failure::InvalidCaption("format_long");

#[tokio::test]
async fn a_refused_photo_goes_to_the_other_model_and_the_rest_is_not_held_up() {
    let mut w = World::new(&[1, 2, 3], &[0, 1]);
    w.machines.answers.insert((0, 2), LONG);
    w.passes(1).await;
    assert_eq!(w.open(), [2]);
    w.passes(3).await;
    assert!(w.open().is_empty());
    let asked: Vec<_> = w.machines.asked.iter().filter(|a| a.1 == 2).collect();
    assert_eq!(
        asked,
        [
            &(0, 2, Original),
            &(0, 2, Compact),
            &(0, 2, Pair),
            &(1, 2, Original)
        ]
    );
    assert!(w.given_up().is_empty());
}

#[tokio::test]
async fn a_photo_that_no_model_can_write_ends_with_its_reason_until_the_owner_asks() {
    let mut w = World::new(&[1, 2], &[0, 1]);
    for slot in [0, 1] {
        w.machines.answers.insert((slot, 2), LONG);
    }
    w.passes(20).await;
    assert_eq!(
        (w.open(), w.given_up()),
        (vec![2], vec![(2, "format_long".into())])
    );
    // Three recipes of two models, once each.
    assert_eq!(w.machines.asked.iter().filter(|a| a.1 == 2).count(), 6);
    let seen = &w.report()["given_up"][0];
    assert_eq!(
        (&seen["id"], &seen["text"]),
        (&json!(2), &json!("As far as it came"))
    );
    assert_eq!(seen["sha256"], json!(hash_bytes(b"2").unwrap().sha256));
    let log = w.log();
    assert_eq!(log.matches("caption_given_up").count(), 1);
    assert!(!log.contains("As far"));
    // A model that writes better, and the wish of the owner.
    w.machines.answers.clear();
    w.passes(2).await;
    assert_eq!(w.open(), [2]);
    assert_eq!(w.history.forget(None).unwrap(), 1);
    w.passes(1).await;
    assert!(w.open().is_empty() && w.given_up().is_empty());
    assert_eq!(w.report()["given_up_total"], 0);
}

#[tokio::test]
async fn a_new_request_of_the_owner_is_worth_another_try_with_every_model() {
    let mut w = World::new(&[1], &[0]);
    w.machines.answers.insert((0, 1), LONG);
    w.passes(12).await;
    assert_eq!((w.machines.asked.len(), w.given_up().len()), (3, 1));
    for (number, asked) in [(7, 6), (7, 6), (8, 9)] {
        w.server.asked.insert(1, Uuid::from_u128(number));
        w.passes(12).await;
        assert_eq!((w.machines.asked.len(), w.given_up().len()), (asked, 1));
    }
}

#[tokio::test]
async fn nobody_in_a_photo_is_told_to_the_server_which_offers_it_no_more() {
    let mut w = World::new(&[1, 2, 3], &[0]);
    w.eye.nobody = vec![1, 2, 3];
    // The server says that the owner asked for it.
    w.server.checked = vec![3];
    w.passes(2).await;
    assert_eq!(*w.server.taken.borrow(), [3, 2, 1]);
    assert!(w.open().is_empty() && w.given_up().is_empty());
    let told = w.server.told.borrow();
    let expected = Outcome::NoPerson {
        policy_sha256: "p".into(),
        confidence: Some(0.1),
    };
    assert_eq!(told.last(), Some(&(1, expected)));
    assert_eq!(w.machines.asked, [(0, 3, Original)]);
}

#[tokio::test]
async fn a_failed_person_check_holds_up_only_its_own_photo() {
    let mut w = World::new(&[1, 5, 6, 7, 8], &[0]);
    w.eye.fails = vec![5, 6, 7, 8];
    w.passes(12).await;
    assert_eq!(w.open(), [5, 6, 7, 8]);
    // Three times each, and then once a day.
    assert_eq!(w.server.taken.borrow().len(), 1 + 4 * 3);
    assert!(
        w.given_up()
            .iter()
            .all(|(_, reason)| reason == "analysis_error")
    );
    assert_eq!(w.given_up().len(), 4);
    w.eye.fails.clear();
    w.now.set(w.now.get() + DAY);
    w.passes(1).await;
    assert!(w.open().is_empty() && w.given_up().is_empty());
}

#[tokio::test]
async fn a_missing_file_is_shown_and_looked_for_once_a_day() {
    let mut w = World::new(&[1, 2], &[0]);
    w.server.missing = vec![2];
    w.passes(3).await;
    assert_eq!(
        (w.open(), w.given_up()),
        (vec![2], vec![(2, "unavailable".into())])
    );
    // Its photo is gone from the library.
    w.server.open.borrow_mut().clear();
    w.passes(1).await;
    assert!(w.given_up().is_empty());
}

#[tokio::test]
async fn a_lost_answer_is_waited_for_and_the_photo_is_not_lost() {
    let mut w = World::new(&[1], &[0]);
    w.server.breaks.set(true);
    assert!(w.pass().await.is_err());
    w.server.breaks.set(false);
    w.passes(1).await;
    assert_eq!(w.machines.asked.len(), 1);
    w.passes(1).await;
    assert_eq!((w.open(), w.machines.asked.len()), (vec![], 2));
}

#[tokio::test]
async fn a_photo_leaves_the_house_only_after_the_own_computers_and_is_paid_for_once() {
    let mut w = World::new(&[1], &[0, 3]);
    w.machines
        .answers
        .insert((0, 1), Failure::TemporarilyUnavailable);
    w.machines.answers.insert((3, 1), LONG);
    w.passes(1).await;
    // The own computer waits seven minutes, and so does the photo.
    w.passes(1).await;
    assert_eq!(w.machines.asked, [(0, 1, Original)]);
    w.passes(30).await;
    let paid = w.machines.asked.iter().filter(|a| a.0 == 3).count();
    assert_eq!((paid, w.machines.asked.len()), (1, 4));
    assert_eq!(w.given_up().len(), 1);
}

#[tokio::test]
async fn it_waits_for_the_computer_that_is_away() {
    let mut w = World::new(&[1, 2], &[0, 1]);
    w.machines.answers.insert((0, 1), LONG);
    w.machines.away = vec![1];
    w.passes(6).await;
    assert_eq!(
        (w.open(), w.given_up()),
        (vec![1], vec![(1, "format_long".into())])
    );
    w.machines.away.clear();
    w.passes(1).await;
    assert!(w.open().is_empty() && w.given_up().is_empty());
    // With none at all nothing is given up for it.
    *w.server.open.borrow_mut() = vec![3];
    w.machines.away = vec![0, 1];
    assert!(w.pass().await.is_err());
    assert!(w.given_up().is_empty());
}

#[tokio::test]
async fn a_photo_that_never_reached_the_hosted_service_is_tried_again() {
    let mut w = World::new(&[1], &[3]);
    w.machines.answers.insert((3, 1), Failure::NotSent);
    w.passes(12).await;
    assert_eq!(w.machines.asked.len(), 3);
    assert_eq!(w.given_up(), [(1, "not_sent".into())]);
    w.machines.answers.clear();
    w.now.set(w.now.get() + DAY);
    w.passes(1).await;
    assert!(w.open().is_empty() && w.given_up().is_empty());
}

#[tokio::test]
async fn the_list_comes_back_after_the_library_was_away() {
    let mut w = World::new(&[1, 2], &[0]);
    w.eye.fails = vec![1];
    w.machines.answers.insert((0, 2), LONG);
    w.passes(12).await;
    let list = w.given_up();
    assert_eq!(list.len(), 2);
    let open = std::mem::take(&mut *w.server.open.borrow_mut());
    w.passes(1).await;
    assert!(w.given_up().is_empty());
    *w.server.open.borrow_mut() = open;
    w.passes(1).await;
    let mut back = w.given_up();
    back.sort();
    assert_eq!(
        back,
        [(1, "analysis_error".into()), (2, "format_long".into())]
    );
}
