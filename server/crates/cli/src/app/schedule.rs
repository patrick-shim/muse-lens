//! The profiles that this computer collects from by itself, again and again.
use super::*;
use muselens_core::collection::chosen::SETS;
use muselens_language::{phrase, say};

/// As it is written here, as the app calls it, and as it is told.
const EVERY: [(&str, &str, &str); 3] = [
    ("week", "week", "every week"),
    ("two-weeks", "two_weeks", "every two weeks"),
    ("month", "month", "every month"),
];

#[derive(clap::Args)]
pub(super) struct ScheduleChange {
    /// All profiles of one set that this computer collects by itself at intervals, up to 10
    /// in the order to collect. When left out, it shows the current ones
    #[arg(value_name = "PROFILE")]
    profiles: Vec<String>,
    /// Number of the set to change. A new number makes a new set. Each set has its own
    /// interval, and the others stay as they are. When left out, the first set
    #[arg(long, value_parser = clap::value_parser!(u8).range(1..=SETS as i64))]
    set: Option<u8>,
    /// Interval, counted from the day when the set was last finished. When left out, the
    /// current one, and two weeks for a new set
    #[arg(long, value_parser = ["week", "two-weeks", "month"])]
    every: Option<String>,
    /// Move profiles into this set, also from another set or another computer
    #[arg(long, requires = "profiles")]
    take: bool,
    /// Do not collect this set any more
    #[arg(long, conflicts_with_all = ["profiles", "every", "take"])]
    none: bool,
    /// Take the set (--set) of another computer that is off or gone to this one: name or
    /// number of that computer
    #[arg(long, value_name = "COMPUTER", requires = "set", conflicts_with_all = ["profiles", "every", "none"])]
    from: Option<String>,
    /// Change the set (--set) of another computer instead of this one: name or number of that
    /// computer. It may be running, and a profile that it is collecting is finished
    #[arg(
        long,
        value_name = "COMPUTER",
        requires = "set",
        conflicts_with = "from"
    )]
    of: Option<String>,
    /// Delete that set instead of taking it
    #[arg(long, requires = "from")]
    drop: bool,
}

fn told(schedule: &Value) -> String {
    let when = |at: &Value| {
        crate::shared::time::shown(at).unwrap_or_else(|| say!("an unknown time").into())
    };
    let one = |computer: &Value, name: &str| {
        let every = EVERY
            .iter()
            .find(|(_, every, _)| computer["every"] == *every);
        let every = every.map_or(say!("at a set interval"), |(_, _, words)| phrase(words));
        let profiles = computer["profiles"].as_array().into_iter().flatten();
        let profiles: Vec<_> = profiles
            .map(|one| {
                let left = computer["due"] == true && one["left"] != true;
                format!(
                    "@{}{}",
                    text(&one["username"]),
                    if left { say!("(done)") } else { "" }
                )
            })
            .collect();
        let next = match (computer["due"] == true, computer["late"] == true) {
            (_, true) => say!(
                "it has been due since {time} and was not collected for more than 3 days",
                time = when(&computer["due_at"])
            ),
            (true, _) => say!(
                "it has been due since {time}",
                time = when(&computer["due_at"])
            ),
            _ => say!("the next time is {time}", time = when(&computer["due_at"])),
        };
        let next = match (computer["removed"] == true, computer["silent"] == true) {
            (true, _) => say!(
                "{next}. This computer was disconnected, so other computers can choose the profiles",
                next
            ),
            (_, true) => say!(
                "{next}. Nothing was heard from this computer for a long time",
                next
            ),
            _ => next,
        };
        say!(
            "{name}, set {number}: {profiles} {every}. {next}.",
            number = text(&computer["set"]),
            profiles = profiles.join(", "),
            name,
            every,
            next
        )
    };
    let mine = schedule["mine"].as_array().into_iter().flatten();
    let mut lines: Vec<_> = mine.map(|own| one(own, say!("This computer"))).collect();
    if lines.is_empty() {
        lines.push(say!("This computer has no profiles that it collects at intervals.").to_owned());
    } else if schedule["paused"] == true {
        lines.push(
            say!("It is paused, so it does not begin when they are due. To continue: muselens app resume").to_owned(),
        );
    }
    let others = schedule["others"].as_array().into_iter().flatten();
    lines.extend(others.map(|other| one(other, &text(&other["name"]))));
    let picked = schedule["picked"].as_array().into_iter().flatten();
    lines.extend(picked.map(|other| {
        let names = other["profiles"].as_array().into_iter().flatten();
        let names: Vec<_> = names.map(|name| format!("@{}", text(name))).collect();
        say!(
            "{name}: {profiles} chosen to be collected now.",
            name = text(&other["name"]),
            profiles = names.join(", ")
        )
    }));
    lines.join("\n")
}

/// The one other computer with sets that is meant by this name or number.
fn other<'a>(schedule: &'a Value, named: &str) -> std::result::Result<&'a str, Failure> {
    let others = schedule["others"].as_array().into_iter().flatten();
    let ids: std::collections::BTreeSet<_> = others
        .filter(|one| one["name"] == named || one["computer"] == named)
        .filter_map(|one| one["computer"].as_str())
        .collect();
    let [computer] = ids.into_iter().collect::<Vec<_>>()[..] else {
        return Err(Failure::new(
            Exit::Refused,
            "unknown_computer",
            say!(
                "There is no other computer {named} with a set, or more than one.",
                named
            ),
        ));
    };
    Ok(computer)
}

impl App<'_> {
    pub(super) async fn schedule(&self, change: ScheduleChange) -> Done {
        let known = async || Ok::<_, Failure>(self.view().await?["schedule"].take());
        if let Some(from) = &change.from {
            let before = known().await?;
            let computer = other(&before, from)?;
            let command = json!({"type": "schedule-left", "computer": computer, "set": change.set, "take": !change.drop});
            return self.once(command).await;
        }
        if change.none || change.every.is_some() || !change.profiles.is_empty() {
            let before = known().await?;
            let of = change
                .of
                .as_deref()
                .map(|of| other(&before, of))
                .transpose()?;
            let own = match change.set {
                Some(set) => {
                    let sets = if of.is_some() { "others" } else { "mine" };
                    let mut sets = before[sets].as_array().into_iter().flatten();
                    let meant = |one: &&Value| {
                        one["set"] == set && of.is_none_or(|of| one["computer"] == of)
                    };
                    sets.find(meant).unwrap_or(&Value::Null)
                }
                None => &before["own"],
            };
            if of.is_some() && own.is_null() {
                return Err(Failure::new(
                    Exit::Refused,
                    "not_known",
                    say!("That computer has no such set."),
                ));
            }
            let every = match &change.every {
                Some(wanted) => EVERY.iter().find(|(word, _, _)| word == wanted),
                None => EVERY.iter().find(|(_, every, _)| own["every"] == *every),
            };
            let every = every.unwrap_or(&EVERY[1]).1;
            let names = if change.none || !change.profiles.is_empty() {
                json!(change.profiles)
            } else {
                let kept = own["profiles"].as_array().into_iter().flatten();
                kept.map(|one| one["username"].clone()).collect()
            };
            if !change.none && names.as_array().is_none_or(Vec::is_empty) {
                return Err(Failure::new(
                    Exit::Refused,
                    "not_known",
                    say!(
                        "This set has no profiles yet. Also write the names of the profiles to collect."
                    ),
                ));
            }
            let mut command = json!({"type": "schedule", "names": names, "every": every});
            if let Some(set) = change.set {
                command["set"] = json!(set);
            }
            if change.take {
                command["take"] = names;
            }
            if let Some(of) = of {
                command["computer"] = json!(of);
            }
            // One that was changed elsewhere since is not covered.
            if !own.is_null() {
                let had = own["profiles"].as_array().into_iter().flatten();
                let had: Vec<_> = had.map(|one| &one["username"]).collect();
                command["was"] = json!({"names": had, "every": own["every"]});
            }
            return self.once(command).await;
        }
        let schedule = known().await?;
        if schedule.is_null() {
            return Err(Failure::new(
                Exit::Refused,
                "not_known",
                say!(
                    "The app does not know the profiles for its intervals yet. Try again once it is connected to the server."
                ),
            ));
        }
        self.out.tell(&schedule, || told(&schedule));
        Ok(())
    }
}
