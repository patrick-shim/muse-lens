//! Which record of a post a slide of its page is. A record keeps its number for good, and the
//! owner of a post can remove slides, so a photo is known by its own name and not by its place.
use super::Media;
use crate::base::error::{CarouselHistoryReason, Error, Kind, Result};
use muselens_core::{
    contracts::discovery::{PostResumeResponse, ResumeSlide},
    photos::media::AssetKind,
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
    /// What the log says of the absent records. Only the server knows whether a photo is on the
    /// NAS, and it asks for the ones that it does not have.
    pub(super) fn absence(&self) -> Option<String> {
        let list = |records: &[&Stored]| {
            let numbers: Vec<_> = records
                .iter()
                .map(|slide| slide.number.to_string())
                .collect();
            numbers.join(", ")
        };
        let absent = self.stored.iter().filter(|slide| !slide.taken);
        // The numbers had moved once, and one photo was stored under two of them.
        let twin = |slide: &Stored| {
            let mut others = self
                .stored
                .iter()
                .filter(|other| other.taken && other.photo);
            others.find(|other| slide.photo && slide.name.is_some() && other.name == slide.name)
        };
        let (twins, gone): (Vec<_>, Vec<_>) = absent.partition(|slide| twin(slide).is_some());
        let (missing, kept): (Vec<_>, Vec<_>) =
            gone.iter().partition(|slide| slide.photo && !slide.ready);
        let mut told = Vec::new();
        if !kept.is_empty() {
            told.push(format!(
                "The post does not have the slides of records {} any more. What was saved of them is kept.",
                list(&kept)
            ));
        }
        if !missing.is_empty() {
            told.push(format!(
                "The post does not have the slides of records {} any more, and the server has no photo of them.",
                list(&missing)
            ));
        }
        told.extend(twins.into_iter().filter_map(|slide| {
            let same = twin(slide)?.number;
            Some(format!(
                "Record {} is the same photo as record {same}.",
                slide.number
            ))
        }));
        (!told.is_empty()).then(|| told.join(" "))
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
mod tests;
