//! Tells the owner's phones what does not pass by itself.
mod push;
use muselens_core::{
    Error, ErrorKind, Result,
    computers::phone_alarms::{Browser, Notice, PhoneAlarms, PhoneBook, Reachable, Seen},
    contracts::phones::{PhoneAdd, Phones as Shown},
    services::web_views::ProgressReader,
};
use muselens_language::say;
use push::{Push, Sent, checked};
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};
use tokio::sync::{Mutex, OnceCell, watch};
use uuid::Uuid;

/// How often it is looked whether something is to be told.
const EVERY: Duration = Duration::from_secs(60);
/// A notification that no phone took is tried again at the next looks, for so long.
const TRIES: u8 = 30;

/// A phone by the address of its browser, so that the same one is never there twice.
fn id_of(browser: &Browser) -> Uuid {
    let hash = Sha256::digest(&browser.endpoint);
    let mut id = [0; 16];
    id.copy_from_slice(&hash[..16]);
    Uuid::from_bytes(id)
}

/// The way to a phone. Another one stands in its place in the tests.
#[async_trait::async_trait]
trait Courier: Send + Sync {
    fn public_key(&self) -> String;
    async fn send(&self, browser: &Browser, notice: &Notice) -> Result<Sent>;
}
#[async_trait::async_trait]
impl Courier for Push {
    fn public_key(&self) -> String {
        Push::public_key(self)
    }
    async fn send(&self, browser: &Browser, notice: &Notice) -> Result<Sent> {
        Push::send(self, browser, notice).await
    }
}

pub struct Phones {
    book: Arc<dyn PhoneBook>,
    /// Made when the key was read, which needs the database.
    courier: OnceCell<Box<dyn Courier>>,
    /// The phones as they were read last, for when the database is what is away.
    last: Mutex<Vec<Reachable>>,
}

impl Phones {
    pub(crate) fn new(book: Arc<dyn PhoneBook>) -> Self {
        Self {
            book,
            courier: OnceCell::new(),
            last: Mutex::default(),
        }
    }
    pub(crate) fn start(
        book: Arc<dyn PhoneBook>,
        progress: Arc<dyn ProgressReader>,
        stop: watch::Receiver<bool>,
    ) -> Arc<Self> {
        let phones = Arc::new(Self::new(book));
        tokio::spawn(watching(Arc::clone(&phones), progress, stop));
        phones
    }
    async fn courier(&self) -> Result<&dyn Courier> {
        let make = async || {
            let key = self.book.signing_key(&Push::fresh_key()?).await?;
            Ok::<Box<dyn Courier>, Error>(Box::new(Push::new(&key)?))
        };
        Ok(self.courier.get_or_try_init(make).await?.as_ref())
    }
    async fn read(&self) -> Result<Vec<Reachable>> {
        let now = self.book.phones().await?;
        self.last.lock().await.clone_from(&now);
        Ok(now)
    }
    pub(crate) async fn shown(&self) -> Result<Shown> {
        Ok(Shown {
            key: self.courier().await?.public_key(),
            phones: self
                .read()
                .await?
                .into_iter()
                .map(|one| one.phone)
                .collect(),
        })
    }
    pub(crate) async fn add(&self, wish: PhoneAdd, actor: &str) -> Result<()> {
        let name = wish.name.trim();
        if name.is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
            return Err(Error::invalid("The name of the phone is invalid."));
        }
        let browser = checked(Browser {
            endpoint: wish.endpoint,
            p256dh: wish.p256dh,
            auth: wish.auth,
        })?;
        let id = id_of(&browser);
        self.book.add(id, name, &browser, actor).await?;
        tracing::info!(event="phone_added",phone_id=%id,"A phone is notified from now on");
        self.read().await?;
        Ok(())
    }
    pub(crate) async fn remove(&self, id: Uuid, actor: &str) -> Result<()> {
        // The same wish again finds its work done.
        if self.book.remove(id, actor).await? {
            tracing::info!(event="phone_removed",phone_id=%id,"A phone is no longer notified");
        }
        self.read().await?;
        Ok(())
    }
    /// One notification for the owner to see that it works.
    pub(crate) async fn attempt(&self, id: Uuid) -> Result<()> {
        let phones = self.read().await?;
        let Some(phone) = phones.into_iter().find(|one| one.phone.id == id) else {
            return Err(Error::not_found("This phone is not notified."));
        };
        let notice = Notice {
            tag: "try".into(),
            title: say!("Notifications work").into(),
            body: say!("You are told like this when something needs you.").into(),
        };
        match self.tell_one(&phone, &notice).await? {
            Sent::Taken => Ok(()),
            Sent::Gone => Err(Error::not_found("This phone is not notified.")),
            Sent::Failed => Err(Error::unavailable("The push service did not take it.")),
        }
    }
    async fn tell_one(&self, to: &Reachable, notice: &Notice) -> Result<Sent> {
        let id = to.phone.id;
        let sent = self.courier().await?.send(&to.browser, notice).await?;
        // What the database does not take now is only the note about it.
        let noted = match sent {
            Sent::Gone => self.book.remove(id, "server").await.map(drop),
            taken => self.book.reached(id, taken == Sent::Taken).await,
        };
        if let Err(error) = noted {
            tracing::debug!(event="phone_not_noted",error_type=%error.code,detail=%error.message);
        }
        tracing::info!(event="phone_told",phone_id=%id,notice=notice.tag,outcome=?sent,"A notification for a phone");
        Ok(sent)
    }
    /// Gives back those that did not get it now and may later.
    async fn tell(&self, notice: &Notice, to: &[Reachable]) -> Vec<Reachable> {
        let mut left = Vec::new();
        for phone in to {
            match self.tell_one(phone, notice).await {
                Ok(Sent::Failed) | Err(_) => left.push(phone.clone()),
                Ok(_) => {}
            }
        }
        left
    }
}

/// Notifications that some phones did not get yet.
struct Late {
    notice: Notice,
    to: Vec<Reachable>,
    tries: u8,
}

struct Watch {
    phones: Arc<Phones>,
    progress: Arc<dyn ProgressReader>,
    alarms: Option<PhoneAlarms>,
    late: Vec<Late>,
}
impl Watch {
    async fn look(&mut self, now: i64) {
        let progress = self.progress.progress().await;
        // Any other failure says nothing about the owner's things.
        let away = matches!(&progress, Err(error) if error.kind == ErrorKind::Unavailable);
        if self.alarms.is_none() {
            match self.phones.book.told().await {
                Ok(told) => self.alarms = Some(PhoneAlarms::new(told)),
                // A server that starts without its database does not know what was told.
                Err(_) if away => self.alarms = Some(PhoneAlarms::default()),
                Err(_) => return,
            }
        }
        let Some(alarms) = &mut self.alarms else {
            return;
        };
        let before = alarms.told.clone();
        let news = match &progress {
            Ok(progress) => {
                let waiting: Vec<_> = progress.waiting.iter().map(|job| job.reason).collect();
                let seen = Seen::Known {
                    problems: &progress.problems,
                    waiting: &waiting,
                };
                alarms.look(seen, now)
            }
            Err(_) if away => alarms.look(Seen::Away, now),
            Err(_) => return,
        };
        if alarms.told != before
            && let Err(error) = self.phones.book.keep(&alarms.told).await
        {
            tracing::warn!(event="phone_told_not_kept",error_type=%error.code,detail=%error.message);
        }
        let to = match self.phones.read().await {
            Ok(now) => now,
            Err(_) => self.phones.last.lock().await.clone(),
        };
        let news = news.into_iter().map(|notice| Late {
            notice,
            to: to.clone(),
            tries: TRIES,
        });
        for mut one in std::mem::take(&mut self.late).into_iter().chain(news) {
            // One that was removed meanwhile gets nothing any more.
            one.to
                .retain(|phone| to.iter().any(|now| now.phone.id == phone.phone.id));
            one.to = self.phones.tell(&one.notice, &one.to).await;
            one.tries -= 1;
            if one.tries > 0 && !one.to.is_empty() {
                self.late.push(one);
            }
        }
    }
}

async fn watching(
    phones: Arc<Phones>,
    progress: Arc<dyn ProgressReader>,
    mut stop: watch::Receiver<bool>,
) {
    let mut watch = Watch {
        phones,
        progress,
        alarms: None,
        late: Vec::new(),
    };
    loop {
        tokio::select! {
            () = tokio::time::sleep(EVERY) => {}
            _ = stop.wait_for(|stopped| *stopped) => return,
        }
        watch.look(chrono::Utc::now().timestamp()).await;
    }
}

#[cfg(test)]
pub(crate) mod tests;
