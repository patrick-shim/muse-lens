//! In which order the photos of the server get their captions: first those that the owner asked
//! for, also when that was while others were written, and then the others, newest first.
use super::*;
use muselens_client_engine::captions::caption_server::CaptionServer;
use muselens_core::contracts::captions::{CaptionOffer, CaptionOffers};
use std::collections::{HashSet, VecDeque};

const LOOKS_FOR_ASKED: Duration = Duration::from_secs(10);

/// The pages of the server.
pub(crate) trait Pages {
    async fn waiting(&self, before: i64) -> Result<CaptionOffers>;
    /// Only those that the owner asked for.
    async fn asked(&self, before: i64) -> Result<CaptionOffers>;
}
impl Pages for CaptionServer {
    async fn waiting(&self, before: i64) -> Result<CaptionOffers> {
        Ok(CaptionServer::waiting(self, before).await?)
    }
    async fn asked(&self, before: i64) -> Result<CaptionOffers> {
        Ok(CaptionServer::asked(self, before).await?)
    }
}

pub(crate) struct Queue {
    archive: Uuid,
    page: VecDeque<CaptionOffer>,
    before: i64,
    ended: bool,
    /// Those that the owner asked for. They go before the page.
    asked: VecDeque<CaptionOffer>,
    /// The requests that were offered in this pass.
    had: HashSet<(i64, Uuid)>,
    /// When it looked for requests last.
    looked: Instant,
}
impl Queue {
    pub async fn open(server: &impl Pages, archive: Uuid) -> Result<Self> {
        let mut queue = Self {
            archive,
            page: VecDeque::new(),
            before: i64::MAX,
            ended: false,
            asked: VecDeque::new(),
            had: HashSet::new(),
            looked: Instant::now(),
        };
        queue.turn_page(server).await?;
        queue.look_for_asked(server).await?;
        Ok(queue)
    }
    /// The photos of the first page.
    pub fn on_this_page(&self) -> Vec<i64> {
        self.page.iter().map(|offer| offer.photo).collect()
    }
    /// The requests that come next.
    pub fn requests(&self) -> Vec<(i64, Uuid)> {
        let one = |offer: &CaptionOffer| offer.request.map(|request| (offer.photo, request));
        self.asked.iter().filter_map(one).collect()
    }
    pub async fn next(&mut self, server: &impl Pages) -> Result<Option<CaptionOffer>> {
        if self.asked.is_empty() && self.looked.elapsed() >= LOOKS_FOR_ASKED {
            self.look_for_asked(server).await?;
        }
        let next = match self.asked.pop_front() {
            Some(offer) => Some(offer),
            None => self.next_of_page(server).await?,
        };
        if let Some((photo, request)) = next
            .as_ref()
            .and_then(|one| Some((one.photo, one.request?)))
        {
            self.had.insert((photo, request));
        }
        Ok(next)
    }
    async fn look_for_asked(&mut self, server: &impl Pages) -> Result<()> {
        self.looked = Instant::now();
        let mut before = i64::MAX;
        while self.asked.is_empty() {
            // A server from before this refuses it. They come with the others then, and a
            // server that is away is noticed with the next photo.
            let Ok(page) = server.asked(before).await else {
                return Ok(());
            };
            self.is_of_archive(&page)?;
            let Some(last) = page.photos.last().map(|offer| offer.photo) else {
                return Ok(());
            };
            // Whatever the server says, this comes to its end.
            if last >= before {
                return Err("order".into());
            }
            before = last;
            let had = &self.had;
            let is_new = |offer: &CaptionOffer| {
                let request = offer.request.map(|request| (offer.photo, request));
                request.is_some_and(|request| !had.contains(&request))
            };
            self.asked = page.photos.into_iter().filter(is_new).collect();
        }
        Ok(())
    }
    /// The next one of the page that did not come before as a request.
    async fn next_of_page(&mut self, server: &impl Pages) -> Result<Option<CaptionOffer>> {
        loop {
            if self.page.is_empty() && !self.ended {
                self.turn_page(server).await?;
            }
            let Some(offer) = self.page.pop_front() else {
                return Ok(None);
            };
            // Whatever the server says, a pass comes to its end.
            if !(1..self.before).contains(&offer.photo) {
                return Err("order".into());
            }
            self.before = offer.photo;
            let had = |request| self.had.contains(&(offer.photo, request));
            if !offer.request.is_some_and(had) {
                return Ok(Some(offer));
            }
        }
    }
    async fn turn_page(&mut self, server: &impl Pages) -> Result<()> {
        let page = server.waiting(self.before).await?;
        self.is_of_archive(&page)?;
        self.ended = page.photos.is_empty();
        self.page = page.photos.into();
        Ok(())
    }
    fn is_of_archive(&self, page: &CaptionOffers) -> Result<()> {
        if page.archive == self.archive {
            Ok(())
        } else {
            Err("archive".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use muselens_client_engine::base::hash::hash_bytes;
    use std::cell::{Cell, RefCell};

    /// Two photos on a page. An older server knows no question for requests.
    #[derive(Default)]
    struct Server {
        photos: RefCell<Vec<(i64, Option<Uuid>)>>,
        old: Cell<bool>,
    }
    impl Server {
        fn page(&self, before: i64, asked: bool) -> CaptionOffers {
            let photos = self.photos.borrow();
            let mut photos: Vec<_> = photos
                .iter()
                .filter(|(id, request)| *id < before && (!asked || request.is_some()))
                .map(|(photo, request)| CaptionOffer {
                    photo: *photo,
                    identity: hash_bytes(b"x").unwrap(),
                    person_checked: true,
                    request: *request,
                    captioned: false,
                })
                .collect();
            photos.sort_by_key(|offer| -offer.photo);
            photos.truncate(2);
            CaptionOffers {
                archive: Uuid::nil(),
                photos,
            }
        }
    }
    impl Pages for Server {
        async fn waiting(&self, before: i64) -> Result<CaptionOffers> {
            Ok(self.page(before, false))
        }
        async fn asked(&self, before: i64) -> Result<CaptionOffers> {
            if self.old.get() {
                return Err("refused".into());
            }
            Ok(self.page(before, true))
        }
    }
    async fn rest(queue: &mut Queue, server: &Server) -> Vec<i64> {
        let mut seen = Vec::new();
        while let Some(offer) = queue.next(server).await.unwrap() {
            seen.push(offer.photo);
        }
        seen
    }
    fn server() -> Server {
        let request = |id| Some(Uuid::from_u128(id));
        let photos = vec![
            (9, None),
            (8, None),
            (5, None),
            (3, request(1)),
            (2, request(2)),
        ];
        Server {
            photos: RefCell::new(photos),
            old: Cell::new(false),
        }
    }

    #[tokio::test]
    async fn what_the_owner_asked_for_comes_first_and_once() {
        let server = server();
        let mut queue = Queue::open(&server, Uuid::nil()).await.unwrap();
        assert_eq!(queue.on_this_page(), [9, 8]);
        assert_eq!(queue.requests().len(), 2);
        assert_eq!(rest(&mut queue, &server).await, [3, 2, 9, 8, 5]);
        server.old.set(true);
        let mut queue = Queue::open(&server, Uuid::nil()).await.unwrap();
        assert_eq!(rest(&mut queue, &server).await, [9, 8, 5, 3, 2]);
        assert!(Queue::open(&server, Uuid::max()).await.is_err());
    }

    #[tokio::test]
    async fn a_request_that_comes_meanwhile_is_the_next_one() {
        let server = server();
        let mut queue = Queue::open(&server, Uuid::nil()).await.unwrap();
        for _ in 0..3 {
            queue.next(&server).await.unwrap();
        }
        // Three are open that had their turn, and two new ones on the pages behind them.
        *server.photos.borrow_mut() = vec![
            (8, None),
            (3, Some(Uuid::from_u128(1))),
            (2, Some(Uuid::from_u128(2))),
            (1, Some(Uuid::from_u128(3))),
        ];
        queue.looked = Instant::now().checked_sub(LOOKS_FOR_ASKED).unwrap();
        assert_eq!(rest(&mut queue, &server).await, [1, 8]);
    }
}
