//! Which record of a post a slide of its page is. A record keeps its number for good, and the
//! owner of a post can remove slides, so a photo is known by its own name and not by its place.
use super::Media;
use crate::error::{CarouselHistoryReason, Error, Kind, Result};
use muselens_core::{
    contracts::discovery::{PostResumeResponse, ResumeSlide},
    media::AssetKind,
};
use std::collections::BTreeSet;

/// What Instagram calls a photo. It is the same in every size.
fn name_of(path: &str) -> Option<String> {
    let name = path.rsplit('/').next()?;
    (!name.is_empty()).then(|| name.to_owned())
}
#[derive(Clone, PartialEq, Eq)]
struct Seen {
    photo: bool,
    name: Option<String>,
}
impl Seen {
    fn of(item: &Media) -> Self {
        let url = item.url.as_deref().and_then(|url| url.parse().ok());
        Self {
            photo: item.kind == "photo",
            name: url.and_then(|url: reqwest::Url| name_of(url.path())),
        }
    }
}
struct Stored {
    number: i64,
    photo: bool,
    name: Option<String>,
    width: Option<i64>,
    ready: bool,
    taken: bool,
}
impl Stored {
    fn of(slide: &ResumeSlide) -> Self {
        Self {
            number: slide.slide_index,
            photo: slide.kind.as_str() == "photo",
            name: slide.source_path.as_deref().and_then(name_of),
            width: slide.width,
            ready: slide.state.as_str() != "redeclare",
            taken: false,
        }
    }
}
/// By what the records are found.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Trust {
    /// Not one photo was recognised yet, so an unknown one can mean that the names changed.
    #[default]
    Unproven,
    /// The page has photos of the records under their names, so an unknown one is new.
    Names,
    /// Every name changed, but the post is as it was.
    Order,
}
/// What the walks through one page told, one after the other.
#[derive(Default)]
pub(super) struct Looks {
    trust: Trust,
    /// The page of the last walk, when it ended before every record was found.
    short: Option<Vec<Seen>>,
    count: u32,
}
impl Looks {
    /// A page that tells something else every time is not believed.
    const MOST: u32 = 3;
    pub(super) fn count(&self) -> u32 {
        self.count
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// The record has what the page shows.
    Kept(i64),
    /// The record is there, but the photo is needed.
    Wanted(i64),
    /// The page has the photo wider than it was taken.
    Wider(i64, i64),
    New(i64),
    /// The page showed this photo before.
    Repeated,
    /// Nothing may be taken before the end of the page is known.
    Unsure,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum End {
    /// Every record was seen or is known to be gone.
    Whole,
    /// Open the page again before anything is decided.
    Again(&'static str),
}
pub(super) struct Slides {
    stored: Vec<Stored>,
    complete: bool,
    trust: Trust,
    /// Whether a record from before has the name of its photo.
    named: bool,
    recognised: bool,
    unsure: bool,
    last: i64,
    seen: Vec<Seen>,
    names: BTreeSet<String>,
}
impl Slides {
    pub(super) fn new(resume: &PostResumeResponse, looks: &Looks) -> Result<Self> {
        let mut stored: Vec<_> = resume.slides.iter().map(Stored::of).collect();
        stored.sort_by_key(|slide| slide.number);
        let code = &resume.shortcode;
        if let Some(wrong) = resume
            .slides
            .iter()
            .find(|slide| slide.stable_key != stable_key(code, slide.slide_index))
            .map(|slide| slide.slide_index)
            .or_else(|| {
                let mut pairs = stored.windows(2);
                pairs
                    .find(|two| two[0].number == two[1].number)
                    .map(|two| two[0].number)
            })
        {
            return Err(refused(CarouselHistoryReason::OrdinalKey, wrong, &stored));
        }
        Ok(Self {
            named: stored.iter().any(|slide| slide.name.is_some()),
            stored,
            complete: resume.carousel_complete,
            trust: looks.trust,
            recognised: false,
            unsure: false,
            last: 0,
            seen: Vec::new(),
            names: BTreeSet::new(),
        })
    }
    pub(super) fn too_many(&self, slide: usize) -> Error {
        refused(
            CarouselHistoryReason::SafetyLimit,
            slide as i64,
            &self.stored,
        )
    }
    /// Whether records stay without a slide when `item` is the last one.
    pub(super) fn wants_more_after(&self, item: &Media) -> bool {
        let here = Seen::of(item);
        let left: Vec<_> = self.stored.iter().filter(|slide| !slide.taken).collect();
        left.len() > usize::from(self.known(&here).is_some())
    }
    /// The stored record of what the page shows, and whether its own name says so.
    fn known(&self, here: &Seen) -> Option<(usize, bool)> {
        let free = || {
            self.stored
                .iter()
                .enumerate()
                .filter(|(_, slide)| !slide.taken && slide.photo == here.photo)
        };
        if here.photo && self.trust != Trust::Order && here.name.is_some() {
            // Of two records of one photo, the one that has it. The other one stays without it.
            let named = free()
                .filter(|(_, slide)| slide.name == here.name)
                .max_by_key(|(at, slide)| (slide.ready, slide.width, std::cmp::Reverse(*at)));
            if let Some((at, _)) = named {
                return Some((at, true));
            }
            if here
                .name
                .as_ref()
                .is_some_and(|name| self.names.contains(name))
            {
                return None;
            }
        }
        let nameless = |slide: &Stored| {
            !here.photo || here.name.is_none() || slide.name.is_none() || self.trust == Trust::Order
        };
        free()
            .find(|(_, slide)| slide.number > self.last && nameless(slide))
            .or_else(|| free().find(|_| !here.photo))
            .map(|(at, _)| (at, false))
    }
    pub(super) fn place(&mut self, item: &Media) -> Place {
        let here = Seen::of(item);
        let known = self.known(&here);
        self.seen.push(here.clone());
        let repeated = here
            .name
            .as_ref()
            .is_some_and(|name| !self.names.insert(name.clone()));
        if known.is_none() && repeated {
            return Place::Repeated;
        }
        let by_name = known.is_some_and(|(_, by_name)| by_name);
        self.recognised |= by_name;
        self.unsure |=
            self.trust == Trust::Unproven && self.named && here.photo && !self.recognised;
        if let Some((at, _)) = known {
            let slide = &mut self.stored[at];
            slide.taken = true;
            self.last = slide.number;
            if self.unsure {
                return Place::Unsure;
            }
            let offered = item.width.map(i64::from);
            return match (slide.ready, slide.width, offered) {
                (false, ..) => Place::Wanted(slide.number),
                (true, Some(taken), Some(offered)) if by_name && offered > taken => {
                    Place::Wider(slide.number, taken)
                }
                _ => Place::Kept(slide.number),
            };
        }
        if self.unsure {
            return Place::Unsure;
        }
        let number = self.stored.last().map_or(1, |slide| slide.number + 1);
        self.stored.push(Stored {
            number,
            photo: here.photo,
            name: here.name,
            width: None,
            ready: true,
            taken: true,
        });
        self.last = number;
        Place::New(number)
    }
    /// The records that no slide of the page is.
    pub(super) fn absent(&self) -> Vec<i64> {
        let left = self.stored.iter().filter(|slide| !slide.taken);
        left.map(|slide| slide.number).collect()
    }
    /// How many records there are when the page showed every one of them.
    pub(super) fn all_seen(&self) -> Option<i64> {
        self.absent().is_empty().then_some(self.stored.len() as i64)
    }
    /// The page has no slide after the one that was placed last.
    pub(super) fn end(&self, looks: &mut Looks) -> Result<End> {
        let mut again = |why| {
            looks.count += 1;
            if looks.count > Looks::MOST {
                return Err(Error::new(Kind::Media));
            }
            Ok(End::Again(why))
        };
        if self.unsure && self.recognised {
            looks.trust = Trust::Names;
            return again("the page has photos that were not there before");
        }
        if self.unsure {
            if !self.same_order() {
                let slide = self.seen.len() as i64;
                return Err(refused(
                    CarouselHistoryReason::NoneKnown,
                    slide,
                    &self.stored,
                ));
            }
            looks.trust = Trust::Order;
            return again("every photo has another name, but the post is as it was");
        }
        let numbers = self.stored.iter().map(|slide| slide.number);
        if !numbers.eq(1..=self.stored.len() as i64) {
            return Err(Error::new(Kind::Media));
        }
        if !self.absent().is_empty() && looks.short.as_ref() != Some(&self.seen) {
            looks.short = Some(self.seen.clone());
            return again("the page ended before every known slide was seen");
        }
        Ok(End::Whole)
    }
    /// Nothing but the names changed: a post that was read to its end has the same slides, and
    /// one that was not has at least those that are known.
    fn same_order(&self) -> bool {
        (!self.complete || self.seen.len() == self.stored.len())
            && self.seen.len() >= self.stored.len()
            && self
                .stored
                .iter()
                .zip(&self.seen)
                .all(|(slide, seen)| slide.photo == seen.photo)
    }
}
pub(super) fn stable_key(shortcode: &str, number: i64) -> String {
    format!("instagram:{shortcode}:{number:04}")
}
pub(super) fn kind_of(item: &Media) -> AssetKind {
    if item.kind == "photo" {
        AssetKind::Photo
    } else {
        AssetKind::Video
    }
}
fn refused(reason: CarouselHistoryReason, slide: i64, stored: &[Stored]) -> Error {
    let last = stored.iter().map(|slide| slide.number).max().unwrap_or(0);
    Error::new(Kind::Validation).at_carousel_history(
        reason,
        usize::try_from(slide).unwrap_or(0),
        stored.len(),
        last,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use muselens_core::contracts::Validate;
    use serde_json::{Value, json};

    /// `p` is a photo and its name, `v` a video. In records `!` says that the photo is needed,
    /// `?` that its name is not known, and `=` how wide it was taken.
    fn record(at: usize, text: &str) -> Value {
        let number = at as i64 + 1;
        let video = text == "v";
        let (rest, width) = text.split_once('=').unwrap_or((text, ""));
        let name = rest.trim_end_matches('!');
        let mut slide = json!({"slide_index":number,"stable_key":stable_key("Post",number),
            "kind":if video{"video"}else{"photo"},
            "state":if video{"skipped_video"}else if rest.ends_with('!'){"redeclare"}else{"retained"}});
        if !video && name != "?" {
            slide["source_path"] = json!(format!("/v/t51/{name}_n.jpg"));
        }
        if let Ok(width) = width.parse::<i64>() {
            slide["width"] = json!(width);
        }
        slide
    }
    fn post(records: &str, complete: bool) -> PostResumeResponse {
        let slides: Vec<_> = records
            .split_whitespace()
            .enumerate()
            .map(|(at, text)| record(at, text))
            .collect();
        PostResumeResponse::decode(
            json!({"shortcode":"Post","post_id":1,"carousel_complete":complete,
            "date_action":"process","terminal_for_job":false,
            "expected_assets":complete.then_some(slides.len()),"slides":slides}),
        )
        .unwrap()
    }
    fn item(text: &str) -> Media {
        let (name, width) = text.split_once('=').unwrap_or((text, "1080"));
        let photo = text != "v";
        Media {
            kind: if photo { "photo" } else { "video" }.into(),
            signature: String::new(),
            next: true,
            url: photo.then(|| format!("https://cdn.example.test/other/{name}_n.jpg?size=1")),
            width: photo.then(|| width.parse().unwrap()),
            offer: Default::default(),
        }
    }
    fn walk(
        post: &PostResumeResponse,
        page: &str,
        looks: &mut Looks,
    ) -> (String, Result<End>, Slides) {
        let mut slides = Slides::new(post, looks).unwrap();
        let places: Vec<_> = page
            .split_whitespace()
            .map(|text| match slides.place(&item(text)) {
                Place::Kept(n) => n.to_string(),
                Place::Wanted(n) => format!("{n}!"),
                Place::Wider(n, taken) => format!("{n}>{taken}"),
                Place::New(n) => format!("+{n}"),
                Place::Repeated => "=".into(),
                Place::Unsure => "?".into(),
            })
            .collect();
        let end = slides.end(looks);
        (places.join(" "), end, slides)
    }
    /// What the last of the walks takes, how many there were, and what is gone.
    fn read(records: &str, complete: bool, page: &str) -> (String, u32, Vec<i64>) {
        let post = post(records, complete);
        let mut looks = Looks::default();
        for walks in 1..=Looks::MOST + 1 {
            let (places, end, slides) = walk(&post, page, &mut looks);
            if end.unwrap() == End::Whole {
                return (places, walks, slides.absent());
            }
        }
        panic!("The same page has to be believed");
    }

    #[test]
    fn a_slide_finds_its_record_by_the_name_of_its_photo() {
        for (records, complete, page, places, walks, gone) in [
            // Nothing changed.
            ("", false, "a v b", "+1 +2 +3", 1, vec![]),
            ("a", false, "a b", "1 +2", 1, vec![]),
            ("a v b!", true, "a v b", "1 2 3!", 1, vec![]),
            // One was removed: before, between and after the others.
            ("a b c", true, "b c", "2 3", 2, vec![1]),
            ("a b c", true, "a c", "1 3", 2, vec![2]),
            ("a b c", true, "a b", "1 2", 2, vec![3]),
            ("a v b", true, "a b", "1 3", 2, vec![2]),
            // One was added, whatever its place.
            ("a b", true, "a c b", "1 +3 2", 1, vec![]),
            ("a b", true, "c a b", "+3 1 2", 2, vec![]),
            ("a b c", true, "a c d v", "1 3 +4 +5", 2, vec![2]),
            // The same photo was once stored twice, because the numbers had moved.
            ("a b b c", true, "a b c", "1 2 4", 2, vec![3]),
            ("a b=1080 b=1440", true, "a b=1080", "1 3", 2, vec![2]),
            // The owner threw one of the two away. The other one is enough, whoever brought it.
            ("a b! b=1440 c", true, "a b=1440 c", "1 3 4", 2, vec![2]),
            ("a b! b c", true, "a b=1440 c", "1 3 4", 2, vec![2]),
            ("a b b! c", true, "a b=1440 c", "1 2 4", 2, vec![3]),
            // A page that shows a slide twice does not add a photo.
            ("a", false, "a b b", "1 +2 =", 1, vec![]),
            // Only a photo known by its name is taken wider.
            (
                "a=1080 b=1080 c=1440",
                true,
                "a=1440 b=1080 c=1080",
                "1>1080 2 3",
                1,
                vec![],
            ),
            ("?=1080", true, "a=1440", "1", 1, vec![]),
            // Records of before have no names. Their order counts, as it did.
            ("? v ?", true, "a v b", "1 2 3", 1, vec![]),
            ("? v ?", true, "a v b c", "1 2 3 +4", 1, vec![]),
            // Every name changed. The order counts, and nothing is taken wider.
            ("a=1080 v b!", true, "c=1440 v d", "1 2 3!", 2, vec![]),
            ("a b!", false, "c d e", "1 2! +3", 2, vec![]),
        ] {
            assert_eq!(
                read(records, complete, page),
                (places.to_owned(), walks, gone),
                "{records} | {page}"
            );
        }
    }

    #[test]
    fn nothing_is_taken_from_a_page_that_may_be_of_another_post() {
        for (records, complete, page) in [
            ("a b", true, "c d e"),
            ("a b", true, "c"),
            ("a v", false, "c d"),
        ] {
            let (places, end, _) = walk(&post(records, complete), page, &mut Looks::default());
            assert!(places.split(' ').all(|place| place == "?"), "{places}");
            let error = end.unwrap_err();
            assert!(error.is_deferrable_carousel_history_conflict());
            assert!(error.diagnostic().contains("reason=none_known"));
        }
    }

    #[test]
    fn a_page_that_ends_elsewhere_every_time_is_never_believed() {
        let post = post("a b c d", true);
        let mut looks = Looks::default();
        for page in ["a", "a b", "a"] {
            assert!(matches!(walk(&post, page, &mut looks).1, Ok(End::Again(_))));
        }
        assert_eq!(
            walk(&post, "a b c", &mut looks).1.unwrap_err().kind,
            Kind::Media
        );
        // The whole post needs no second look.
        assert_eq!(walk(&post, "a b c d", &mut looks).1.unwrap(), End::Whole);
    }

    #[test]
    fn records_that_are_not_those_of_the_post_are_refused() {
        for change in [json!("instagram:Post:0009"), json!("instagram:Other:0002")] {
            let mut post = post("a b", true);
            post.slides[1].stable_key = change.as_str().unwrap().into();
            let error = Slides::new(&post, &Looks::default()).err().unwrap();
            assert!(!error.is_deferrable_carousel_history_conflict());
            assert!(error.diagnostic().contains("reason=ordinal_key; slide=2"));
        }
        let mut twice = post("a b", true);
        twice.slides.push(twice.slides[0].clone());
        assert!(Slides::new(&twice, &Looks::default()).is_err());
    }
}
