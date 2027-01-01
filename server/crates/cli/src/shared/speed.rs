//! How fast is collected, in words: the app and the server tell the same.
use crate::{
    outcome::{Done, agreed},
    shared::{show::text, time::shown},
};
use muselens_language::say;
use muselens_terminal::Consent;
use serde_json::{Value, json};

pub(crate) const NAMES: [&str; 3] = ["slow", "normal", "fast"];

fn called(speed: &Value) -> String {
    let name = text(speed);
    match name.as_str() {
        "slow" => say!("Careful (slow)").into(),
        "normal" => say!("Medium (normal)").into(),
        "fast" => say!("Aggressive (fast)").into(),
        _ => name,
    }
}
fn counted(speed: &Value) -> Option<String> {
    let counted = speed.get("counted").filter(|counted| counted.is_object())?;
    let (posts, lists, most) = (&counted["posts"], &counted["lists"], &counted["most_posts"]);
    Some(match shown(&counted["since"]) {
        Some(at) => say!(
            "Counted anew since {at}: {posts} posts and {lists} lists. In the current collecting hours it opens up to {most} posts.",
            at,
            posts,
            lists,
            most
        ),
        None => say!(
            "Counted in 24 hours: {posts} posts and {lists} lists. In the current collecting hours it opens up to {most} posts.",
            posts,
            lists,
            most
        ),
    })
}
/// Nothing begins anew by a slip.
pub(crate) fn agreed_anew(yes: Consent, speed: &Value) -> Done {
    let now = counted(speed).map_or(String::new(), |now| format!(" {now}"));
    agreed(
        yes,
        say!(
            "This sets the count of today to 0. The more a day is opened, the more easily Instagram refuses requests. The limit of an hour, and the waiting and slowing down after a refusal, stay as they are.{now}",
            now
        ),
        json!({"counted": speed["counted"]}),
    )
}
/// Nor does it get faster by one.
pub(crate) fn agreed_full(yes: Consent, speed: &Value) -> Done {
    agreed(
        yes,
        say!(
            "This takes back the lower limits that are left from an earlier refusal. Instagram may refuse requests again soon, and then nothing is collected for 8 hours or longer. What was counted stays, and so does a wait that has begun."
        ),
        json!({"lowered": speed["lowered"]}),
    )
}
/// The account is the owner's own.
pub(crate) fn agreed_developing(yes: Consent) -> Done {
    agreed(
        yes,
        say!(
            "For 2 hours it collects without the chosen hours, daily limit and rests, but nothing from 22 to 9 o'clock. Instagram refuses requests more easily then, and after that nothing is collected for 8 hours or longer. The limit of an hour stays, and everything is counted: a day that is full afterwards waits as always."
        ),
        json!({}),
    )
}
/// Nothing while it is off.
pub(crate) fn developing(speed: &Value) -> Option<String> {
    let until = shown(&speed["developing"]["until"])?;
    Some(say!(
        "Developer mode is on until {until}: no chosen hours, daily limit or rests, but nothing from 22 to 9 o'clock, and at most {posts} posts an hour for all computers together. A refusal by Instagram ends it.",
        until,
        posts = speed["developing"]["posts_an_hour"]
    ))
}
/// `all`: the server tells of all computers, and each begins its day at a time of its own.
pub(crate) fn told(speed: &Value, all: bool) -> String {
    let offers = speed["offers"].as_array().into_iter().flatten();
    let mut lines: Vec<_> = offers
        .map(|offer| {
            let chosen = offer["speed"] == speed["speed"];
            say!(
                "{mark} {speed}: about {minutes} minutes for 100 posts, at most {posts} a day",
                mark = if chosen { "*" } else { " " },
                speed = called(&offer["speed"]),
                minutes = offer["minutes_for_100_posts"],
                posts = offer["posts_a_day"]
            )
        })
        .collect();
    lines.extend(counted(speed));
    for used in speed["used"].as_array().into_iter().flatten() {
        let part = |name: &str| {
            let part = &used[name];
            say!(
                "{posts} posts, {lists} lists",
                posts = part["posts"],
                lists = part["lists"]
            )
        };
        lines.push(say!(
            "Opened on Instagram: last hour {hour} / 24 hours {day} / busiest hour {busiest}",
            hour = part("last_hour"),
            day = part("last_24_hours"),
            busiest = part("busiest_hour")
        ));
    }
    if let Some(posts) = speed["lowered"]["posts_a_day"].as_i64() {
        lines.push(if speed["lowered"]["refused"] == true {
            say!(
                "Instagram refused requests, so it opens at most {posts} posts a day for now.",
                posts
            )
        } else {
            say!(
                "Instagram became slow, so it opens at most {posts} posts a day for now.",
                posts
            )
        });
    }
    if let Some(from) = shown(&speed["posts_from"]) {
        lines.push(match all && speed["posts_limit"] == "hours" {
            true => say!("The next post is opened at {from} at the earliest.", from),
            false => say!("The next post is opened from {from} on.", from),
        });
    }
    if let Some(developing) = developing(speed) {
        lines.push(developing);
    } else if let Some(until) = shown(&speed["hours"]["day_free_until"]) {
        lines.push(say!("There is no daily limit until {until}. After a refusal or a slowdown the daily limit still holds.", until));
    }
    lines.join("\n")
}
