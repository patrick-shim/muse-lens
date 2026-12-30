//! The rules for the names of commands and options, as far as a program can check them.
use crate::{Consent, Pages, Wait};
use clap::{Arg, ArgAction, Args, Command};

/// Words that say the same as the one we use. `true` for a command, `false` for an option.
const ONE_WORD: [(bool, &[&str], &str); 7] = [
    (true, &["get", "info", "view", "display", "print"], "show"),
    (true, &["ls", "all"], "list"),
    (true, &["rm", "del", "unregister"], "remove"),
    (false, &["text", "query", "find", "filter"], "search"),
    (false, &["apply", "force", "confirm", "really"], "yes"),
    (false, &["dry-run", "plan", "simulate"], "preview"),
    (
        false,
        &["max-wait", "wait-seconds", "deadline", "seconds"],
        "timeout",
    ),
];

/// Every rule that the commands of a program break, one line each. Nothing for one that keeps
/// them. Tests of each program ask this, so that a new command cannot go another way.
pub fn broken(program: &Command) -> Vec<String> {
    let mut program = program.clone();
    program.build();
    let mut wrong = Vec::new();
    if !program.get_arguments().any(|one| long(one) == "json") {
        wrong.push(format!("{} has no --json", program.get_name()));
    }
    let shared = Consent::augment_args(Pages::augment_args(Wait::augment_args(Command::new(""))));
    look(&program, program.get_name(), &shared, &mut wrong);
    wrong
}

/// The commands of a program as others have written them into their own programs: a line for each
/// with its options and values. A test of each program compares them with the list beside it.
pub fn written(program: &Command) -> String {
    let mut program = program.clone();
    program.build();
    let mut lines = Vec::new();
    write(&program, program.get_name(), &mut lines);
    lines.sort();
    lines.join("\n") + "\n"
}

fn write(command: &Command, words: &str, lines: &mut Vec<String>) {
    let mut parts: Vec<String> = command
        .get_arguments()
        .filter(|one| !["help", "version"].contains(&one.get_id().as_str()))
        // Those that every command takes are told once, with the program.
        .filter(|one| !one.is_global_set() || !words.contains(' '))
        .map(shape)
        .collect();
    parts.sort();
    lines.push([vec![words.to_owned()], parts].concat().join(" "));
    for below in command.get_subcommands() {
        if below.get_name() != "help" {
            write(below, &format!("{words} {}", below.get_name()), lines);
        }
    }
}

fn shape(option: &Arg) -> String {
    let short = option.get_short();
    let mut shape = match (option.get_long(), short) {
        (Some(long), Some(short)) => format!("--{long}|-{short}"),
        (Some(long), None) => format!("--{long}"),
        (None, Some(short)) => format!("-{short}"),
        (None, None) => format!("<{}>", option.get_id()),
    };
    if option.get_action().takes_values() {
        let values: Vec<String> = option
            .get_possible_values()
            .iter()
            .map(|one| one.get_name().to_owned())
            .collect();
        if !values.is_empty() {
            shape += &format!("={}", values.join("|"));
        } else if !option.is_positional() {
            shape += "=";
        }
    }
    if option.is_required_set() {
        shape + "!"
    } else {
        shape
    }
}

fn long(option: &Arg) -> &str {
    option.get_long().unwrap_or_default()
}

fn kebab(name: &str) -> bool {
    name.split('-').all(|part| {
        !part.is_empty()
            && part
                .chars()
                .all(|letter| letter.is_ascii_lowercase() || letter.is_ascii_digit())
    })
}

fn look(command: &Command, words: &str, shared: &Command, wrong: &mut Vec<String>) {
    let mut say = |what: String| wrong.push(format!("{words}: {what}"));
    if command.get_about().is_none() {
        say("does not say what it does".into());
    }
    let mut named = |is_command: bool, name: &str| {
        if !kebab(name) {
            say(format!("{name} is not in small letters with -"));
        }
        for (for_command, others, ours) in ONE_WORD {
            if for_command == is_command && others.contains(&name) {
                say(format!("say {ours} instead of {name}"));
            }
        }
    };
    named(true, command.get_name());
    let options: Vec<&Arg> = command
        .get_arguments()
        .filter(|one| !["help", "version"].contains(&one.get_id().as_str()))
        .collect();
    for option in options.iter().filter(|one| !one.is_positional()) {
        named(false, long(option));
    }
    let has = |name: &str| options.iter().any(|one| long(one) == name);
    for option in &options {
        let name = option.get_id();
        if option.get_help().is_none() {
            say(format!("{name} is not explained"));
        }
        let same = shared
            .get_arguments()
            .find(|one| !["", "timeout"].contains(&long(one)) && long(one) == long(option));
        if same.is_some_and(|same| {
            same.get_help().map(ToString::to_string) != option.get_help().map(ToString::to_string)
        }) {
            say(format!("take --{name} from muselens_terminal"));
        }
        let switch = matches!(option.get_action(), ArgAction::SetTrue);
        match long(option) {
            "yes" | "wait" | "watch" | "follow" | "json" | "preview" if !switch => {
                say(format!("--{} takes no value", long(option)));
            }
            "wait" if !has("timeout") => say("--wait needs --timeout".into()),
            "timeout"
                if option
                    .get_value_names()
                    .is_none_or(|unit| unit != ["seconds"]) =>
            {
                say("--timeout counts <seconds>".into());
            }
            "on" if !has("off") => say("--on needs --off".into()),
            _ => {}
        }
    }
    for below in command.get_subcommands() {
        // clap writes this one.
        if below.get_name() != "help" {
            look(
                below,
                &format!("{words} {}", below.get_name()),
                shared,
                wrong,
            );
        }
    }
}

/// What is no longer, or not yet, in the kept list of commands. Others have these in their own
/// programs: before 1.00.00 a changed line is a decision, and after it a line may only be added.
/// `MUSELENS_WRITE=1` writes the list anew.
pub fn changed(commands: &Command, list: &std::path::Path) -> std::io::Result<Vec<String>> {
    let now = written(commands);
    if std::env::var_os("MUSELENS_WRITE").is_some() {
        std::fs::write(list, &now)?;
    }
    let kept = std::fs::read_to_string(list)?;
    let only = |here: &str, there: &str, what: &str| -> Vec<String> {
        let there: Vec<&str> = there.lines().collect();
        here.lines()
            .filter(|line| !there.contains(line))
            .map(|line| format!("{what}: {line}"))
            .collect()
    };
    Ok([
        only(&kept, &now, "gone or changed"),
        only(&now, &kept, "not in the list yet"),
    ]
    .concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn option(name: &'static str) -> Arg {
        Arg::new(name).long(name).help("무엇인지")
    }
    fn program() -> Command {
        Command::new("fixture")
            .about("시험")
            .arg(option("json").global(true).action(ArgAction::SetTrue))
    }

    #[test]
    fn commands_that_keep_the_rules_are_left_alone() {
        #[derive(clap::Args)]
        struct Both {
            #[command(flatten)]
            _wait: crate::Wait,
            #[command(flatten)]
            _yes: crate::Consent,
        }
        let good = <Both as clap::Args>::augment_args(Command::new("keep-one").about("하나만"));
        assert_eq!(broken(&program().subcommand(good)), Vec::<String>::new());
    }

    #[test]
    fn a_line_tells_what_others_wrote_into_their_programs() {
        let set = Command::new("set")
            .arg(Arg::new("name").required(true))
            .arg(option("mode").value_parser(["on", "off"]))
            .arg(option("follow").short('f').action(ArgAction::SetTrue))
            .arg(option("pages"));
        assert_eq!(
            written(&program().subcommand(set)),
            "fixture --json\nfixture set --follow|-f --mode=on|off --pages= <name>!\n"
        );
    }

    #[test]
    fn every_other_way_is_named() {
        let bad = Command::new("ls")
            .arg(option("Upper_Case"))
            .arg(option("apply").action(ArgAction::SetTrue))
            .arg(Arg::new("silent").long("silent"))
            .arg(option("wait"))
            .arg(option("pages"))
            .arg(option("timeout").value_name("SECONDS"))
            .arg(option("on").action(ArgAction::SetTrue));
        assert_eq!(
            broken(&Command::new("fixture").about("시험").subcommand(bad)),
            [
                "fixture has no --json",
                "fixture ls: does not say what it does",
                "fixture ls: say list instead of ls",
                "fixture ls: Upper_Case is not in small letters with -",
                "fixture ls: say yes instead of apply",
                "fixture ls: silent is not explained",
                "fixture ls: take --wait from muselens_terminal",
                "fixture ls: --wait takes no value",
                "fixture ls: take --pages from muselens_terminal",
                "fixture ls: --timeout counts <seconds>",
                "fixture ls: --on needs --off",
            ]
        );
        let alone = Command::new("begin").about("시작").arg(
            option("wait")
                .help("Wait until it has ended")
                .action(ArgAction::SetTrue),
        );
        assert_eq!(
            broken(&program().subcommand(alone)),
            ["fixture begin: --wait needs --timeout"]
        );
    }
}
