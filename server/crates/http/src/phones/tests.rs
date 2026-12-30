use super::*;
use async_trait::async_trait;
use muselens_core::{
    computers::phone_alarms::Told,
    contracts::{
        phones::Phone,
        web::{Problem, ProblemKind, Progress},
    },
    services::web_views::Watermarks,
};
use std::{collections::VecDeque, sync::Mutex as Now};

const T: i64 = 1_800_000_000;

#[derive(Default)]
struct Book {
    away: Now<bool>,
    phones: Now<Vec<Reachable>>,
    told: Now<Told>,
}
impl Book {
    fn there(&self) -> Result<()> {
        if *self.away.lock().unwrap() {
            return Err(Error::database_away());
        }
        Ok(())
    }
}
#[async_trait]
impl PhoneBook for Book {
    async fn signing_key(&self, fresh: &str) -> Result<String> {
        self.there()?;
        Ok(fresh.to_owned())
    }
    async fn phones(&self) -> Result<Vec<Reachable>> {
        self.there()?;
        Ok(self.phones.lock().unwrap().clone())
    }
    async fn add(&self, id: Uuid, name: &str, browser: &Browser, _: &str) -> Result<()> {
        self.remove(id, "").await?;
        self.phones.lock().unwrap().push(Reachable {
            phone: Phone {
                id,
                name: name.to_owned(),
                added_at: chrono::DateTime::from_timestamp(T, 0).unwrap().into(),
                reached_at: None,
                failed: false,
            },
            browser: browser.clone(),
        });
        Ok(())
    }
    async fn remove(&self, id: Uuid, _: &str) -> Result<bool> {
        self.there()?;
        let mut phones = self.phones.lock().unwrap();
        let before = phones.len();
        phones.retain(|one| one.phone.id != id);
        Ok(phones.len() < before)
    }
    async fn reached(&self, _: Uuid, _: bool) -> Result<()> {
        self.there()
    }
    async fn told(&self) -> Result<Told> {
        self.there()?;
        Ok(self.told.lock().unwrap().clone())
    }
    async fn keep(&self, told: &Told) -> Result<()> {
        self.there()?;
        *self.told.lock().unwrap() = told.clone();
        Ok(())
    }
}

/// Answers in turn, and then takes everything.
#[derive(Default)]
struct Service {
    answers: Now<VecDeque<Sent>>,
    sent: Arc<Now<Vec<(String, String)>>>,
}
#[async_trait]
impl Courier for Service {
    fn public_key(&self) -> String {
        "public".into()
    }
    async fn send(&self, browser: &Browser, notice: &Notice) -> Result<Sent> {
        let answer = self.answers.lock().unwrap().pop_front();
        self.sent
            .lock()
            .unwrap()
            .push((browser.endpoint.clone(), notice.tag.clone()));
        Ok(answer.unwrap_or(Sent::Taken))
    }
}

fn with(book: Arc<Book>, service: Service) -> Arc<Phones> {
    let phones = Phones::new(book);
    let _ = phones.courier.set(Box::new(service));
    Arc::new(phones)
}
/// No phone yet, and a service that takes everything.
pub(crate) fn none() -> Arc<Phones> {
    with(Arc::default(), Service::default())
}

#[derive(Default)]
struct Work {
    book: Arc<Book>,
    stopped: Now<bool>,
}
#[async_trait]
impl ProgressReader for Work {
    async fn progress(&self) -> Result<Progress> {
        self.book.there()?;
        let mut progress: Progress = serde_json::from_value(serde_json::json!({
            "running": [], "waiting": [], "waiting_total": 0, "problems": [], "computers": [],
            "today": {"photos_saved":0,"photos_without_person":0,"photos_failed":0,"profiles_finished":0},
        }))
        .unwrap();
        if *self.stopped.lock().unwrap() {
            progress.problems = vec![Problem {
                kind: ProblemKind::Archive,
                username: None,
                count: 1,
                at: None,
                files: Vec::new(),
                said: None,
            }];
        }
        Ok(progress)
    }
    async fn watermarks(&self) -> Result<Watermarks> {
        Ok(Watermarks::default())
    }
}

struct World {
    book: Arc<Book>,
    work: Arc<Work>,
    sent: Arc<Now<Vec<(String, String)>>>,
    watch: Watch,
    minute: i64,
}
impl World {
    async fn new(phones: &[&str], answers: &[Sent]) -> Self {
        let book = Arc::new(Book::default());
        for name in phones {
            let browser = Browser {
                endpoint: (*name).to_owned(),
                p256dh: String::new(),
                auth: String::new(),
            };
            book.add(id_of(&browser), name, &browser, "").await.unwrap();
        }
        let service = Service {
            answers: Now::new(answers.iter().copied().collect()),
            sent: Arc::default(),
        };
        let sent = Arc::clone(&service.sent);
        let work = Arc::new(Work {
            book: Arc::clone(&book),
            stopped: Now::default(),
        });
        Self {
            watch: Watch {
                phones: with(Arc::clone(&book), service),
                progress: work.clone(),
                alarms: None,
                late: Vec::new(),
            },
            book,
            work,
            sent,
            minute: 0,
        }
    }
    async fn pass(&mut self, minutes: i64) {
        for _ in 0..minutes {
            self.minute += 1;
            self.watch.look(T + self.minute * 60).await;
        }
    }
    fn sent(&self) -> Vec<String> {
        let sent = self.sent.lock().unwrap();
        sent.iter().map(|(to, _)| to.clone()).collect()
    }
}

#[tokio::test]
async fn every_phone_is_told_once_and_a_restart_tells_nothing_again() {
    let mut world = World::new(&["one", "two"], &[]).await;
    world.pass(60).await;
    assert!(world.sent().is_empty());
    *world.work.stopped.lock().unwrap() = true;
    world.pass(120).await;
    assert_eq!(world.sent(), ["one", "two"]);

    world.watch.alarms = None;
    world.pass(120).await;
    assert_eq!(world.sent(), ["one", "two"]);
}

#[tokio::test]
async fn what_did_not_get_through_is_sent_again_and_a_gone_phone_is_forgotten() {
    let mut world = World::new(&["one", "two"], &[Sent::Failed, Sent::Gone]).await;
    *world.work.stopped.lock().unwrap() = true;
    world.pass(120).await;
    assert_eq!(world.sent(), ["one", "two", "one"]);
    assert_eq!(world.book.phones().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_service_that_never_answers_is_not_asked_for_ever() {
    let mut world = World::new(&["one"], &[Sent::Failed; 500]).await;
    *world.work.stopped.lock().unwrap() = true;
    world.pass(300).await;
    assert_eq!(world.sent().len(), usize::from(TRIES));
}

#[tokio::test]
async fn it_tells_also_that_the_database_is_away() {
    let mut world = World::new(&["one"], &[]).await;
    world.pass(1).await;
    *world.book.away.lock().unwrap() = true;
    world.pass(120).await;
    assert_eq!(world.sent(), ["one"]);
}

#[tokio::test]
async fn a_phone_that_was_removed_gets_nothing_any_more() {
    let mut world = World::new(&["one"], &[Sent::Failed; 500]).await;
    *world.work.stopped.lock().unwrap() = true;
    while world.sent().is_empty() {
        world.pass(1).await;
    }
    let before = world.sent().len();
    let id = world.book.phones().await.unwrap()[0].phone.id;
    world.watch.phones.remove(id, "").await.unwrap();
    world.pass(10).await;
    assert_eq!(world.sent().len(), before);
}
