//! The profiles that this computer collects from by itself, again and again.
use super::*;
use muselens_core::collection::chosen::SETS;

/// As it is written here, and as the app calls it.
const EVERY: [(&str, &str, &str); 3] = [
    ("week", "week", "1주마다"),
    ("two-weeks", "two_weeks", "2주마다"),
    ("month", "month", "한 달마다"),
];

#[derive(clap::Args)]
pub(super) struct ScheduleChange {
    /// 이 컴퓨터가 주기마다 스스로 받을 한 묶음의 프로필 전부, 받을 순서대로 10개까지. 적지
    /// 않으면 지금 정해 둔 것을 보여 줍니다
    #[arg(value_name = "PROFILE")]
    profiles: Vec<String>,
    /// 바꿀 묶음의 번호. 없는 번호면 새 묶음을 만듭니다. 묶음마다 주기가 따로 있고, 다른 묶음은
    /// 그대로 둡니다. 적지 않으면 첫째 묶음
    #[arg(long, value_parser = clap::value_parser!(u8).range(1..=SETS as i64))]
    set: Option<u8>,
    /// 받는 주기. 마지막으로 다 받은 날부터 셉니다. 적지 않으면 지금 주기, 처음이면 2주
    #[arg(long, value_parser = ["week", "two-weeks", "month"])]
    every: Option<String>,
    /// 다른 묶음이나 다른 컴퓨터에 있는 프로필도 이 묶음으로 옮기기
    #[arg(long, requires = "profiles")]
    take: bool,
    /// 이 묶음은 더 받지 않기
    #[arg(long, conflicts_with_all = ["profiles", "every", "take"])]
    none: bool,
    /// 꺼져 있거나 없어진 다른 컴퓨터의 묶음(--set)을 이 컴퓨터로 가져오기: 그 컴퓨터의 이름이나 번호
    #[arg(long, value_name = "COMPUTER", requires = "set", conflicts_with_all = ["profiles", "every", "none"])]
    from: Option<String>,
    /// 이 컴퓨터가 아니라 다른 컴퓨터의 묶음(--set)을 바꾸기: 그 컴퓨터의 이름이나 번호. 그
    /// 컴퓨터가 켜져 있어도 되고, 받는 중인 프로필은 마저 받습니다
    #[arg(
        long,
        value_name = "COMPUTER",
        requires = "set",
        conflicts_with = "from"
    )]
    of: Option<String>,
    /// 가져오지 않고 그 묶음을 지우기
    #[arg(long, requires = "from")]
    drop: bool,
}

fn told(schedule: &Value) -> String {
    let when =
        |at: &Value| crate::shared::time::in_korea(at).unwrap_or_else(|| "알 수 없는 때".into());
    let one = |computer: &Value, name: &str| {
        let every = EVERY
            .iter()
            .find(|(_, every, _)| computer["every"] == *every);
        let every = every.map_or("정해진 주기마다", |(_, _, words)| words);
        let profiles = computer["profiles"].as_array().into_iter().flatten();
        let profiles: Vec<_> = profiles
            .map(|one| {
                let left = computer["due"] == true && one["left"] != true;
                format!(
                    "@{}{}",
                    text(&one["username"]),
                    if left { "(끝남)" } else { "" }
                )
            })
            .collect();
        let next = match (computer["due"] == true, computer["late"] == true) {
            (_, true) => format!(
                "{}부터 받을 차례인데 3일 넘게 받지 못했습니다",
                when(&computer["due_at"])
            ),
            (true, _) => format!("{}부터 받을 차례입니다", when(&computer["due_at"])),
            _ => format!("다음은 {}입니다", when(&computer["due_at"])),
        };
        let next = match (computer["removed"] == true, computer["silent"] == true) {
            (true, _) => format!("{next}. 연결을 끊은 컴퓨터라 다른 컴퓨터가 고를 수 있습니다"),
            (_, true) => format!("{next}. 이 컴퓨터는 오래 소식이 없습니다"),
            _ => next,
        };
        format!(
            "{name}, 묶음 {}: {} {every}. {next}.",
            text(&computer["set"]),
            profiles.join(", ")
        )
    };
    let mine = schedule["mine"].as_array().into_iter().flatten();
    let mut lines: Vec<_> = mine.map(|own| one(own, "이 컴퓨터")).collect();
    if lines.is_empty() {
        lines.push("이 컴퓨터가 주기마다 받는 프로필은 없습니다.".to_owned());
    } else if schedule["paused"] == true {
        lines.push(
            "일시정지해서 차례가 와도 받지 않습니다. 다시 받으려면 muselens app resume".to_owned(),
        );
    }
    let others = schedule["others"].as_array().into_iter().flatten();
    lines.extend(others.map(|other| one(other, &text(&other["name"]))));
    let picked = schedule["picked"].as_array().into_iter().flatten();
    lines.extend(picked.map(|other| {
        let names = other["profiles"].as_array().into_iter().flatten();
        let names: Vec<_> = names.map(|name| format!("@{}", text(name))).collect();
        format!(
            "{}: {} 지금 받기로 골랐습니다.",
            text(&other["name"]),
            names.join(", ")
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
            format!("묶음이 있는 다른 컴퓨터 가운데 {named}이(가) 없거나 여럿입니다."),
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
                    "그 컴퓨터에 그 묶음이 없습니다.",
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
                    "이 묶음에는 아직 프로필이 없습니다. 받을 프로필의 이름도 함께 적어 주세요.",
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
                "앱이 주기마다 받는 프로필을 아직 알지 못합니다. 서버에 연결된 뒤 다시 하세요.",
            ));
        }
        self.out.tell(&schedule, || told(&schedule));
        Ok(())
    }
}
