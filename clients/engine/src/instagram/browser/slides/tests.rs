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
fn walk(post: &PostResumeResponse, page: &str, looks: &mut Looks) -> (String, Result<End>, Slides) {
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

/// It said that the photos were kept, also when the NAS had none of them.
#[test]
fn the_log_says_what_became_of_a_record_without_a_slide() {
    let gone = "The post does not have the slides of records";
    for (records, page, words) in [
        ("a b", "a b", None),
        (
            "a b v c!",
            "a",
            Some(format!(
                "{gone} 2, 3 any more. What was saved of them is kept. {gone} 4 any more, and the server has no photo of them."
            )),
        ),
        (
            "a b! b c! c",
            "a b c",
            Some(
                "Record 2 is the same photo as record 3. Record 4 is the same photo as record 5."
                    .into(),
            ),
        ),
    ] {
        let mut looks = Looks::default();
        let (.., slides) = walk(&post(records, true), page, &mut looks);
        assert_eq!(slides.absence(), words, "{records} | {page}");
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
