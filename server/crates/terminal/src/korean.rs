//! Korean for everything that clap says by itself: its headings, its own options, and what is
//! wrong with a command. The words of our commands are already Korean.
use clap::{
    Arg, Command, Error,
    builder::StyledStr,
    error::{ContextKind, ContextValue, ErrorKind},
};

const TEMPLATE: &str =
    "{before-help}{about-with-newline}\n쓰는 법: {usage}\n\n{all-args}{after-help}";

/// The program with a help that is Korean throughout.
pub fn spoken(mut program: Command) -> Command {
    program.build();
    speak(program)
}

fn speak(command: Command) -> Command {
    let usage = command.clone().render_usage().to_string();
    command
        .help_template(TEMPLATE)
        .subcommand_help_heading("명령")
        .override_usage(plain_usage(&usage))
        .mut_args(argument)
        .mut_subcommands(|below| {
            // clap writes this one, with a copy of every other command below it.
            if below.get_name() == "help" {
                below.about("명령의 도움말 보기")
            } else {
                speak(below)
            }
        })
}

fn plain_usage(usage: &str) -> String {
    usage
        .trim_start_matches("Usage:")
        .trim()
        .replace("[OPTIONS]", "[옵션]")
        .replace("<COMMAND>", "<명령>")
        .replace("[COMMAND]", "[명령]")
}

fn argument(argument: Arg) -> Arg {
    let argument = match argument.get_id().as_str() {
        "help" => argument.help("도움말 보기").long_help(None),
        "version" => argument.help("버전 보기"),
        _ => argument,
    };
    let heading = if argument.is_positional() {
        "적을 것"
    } else {
        "옵션"
    };
    let more = more(&argument);
    let with = |words: &StyledStr| format!("{words}{more}");
    let help = argument.get_help().map(with);
    let long = argument.get_long_help().map(with);
    let argument = match long {
        Some(long) => argument.long_help(long),
        None => argument,
    };
    argument
        .help_heading(heading)
        .help(help.unwrap_or_default())
        .hide_possible_values(true)
        .hide_default_value(true)
        .hide_env(true)
}

/// What can be written, and what counts when nothing is.
fn more(argument: &Arg) -> String {
    if !argument.get_action().takes_values() {
        return String::new();
    }
    let mut more = String::new();
    let values: Vec<_> = argument
        .get_possible_values()
        .iter()
        .filter(|value| !value.is_hide_set())
        .map(|value| match value.get_help() {
            Some(help) => format!("{}({help})", value.get_name()),
            None => value.get_name().to_owned(),
        })
        .collect();
    if !values.is_empty() {
        more += &format!(" [값: {}]", values.join(", "));
    }
    let usual: Vec<_> = argument
        .get_default_values()
        .iter()
        .map(|value| value.to_string_lossy())
        .collect();
    if !usual.is_empty() {
        more += &format!(" [적지 않으면: {}]", usual.join(" "));
    }
    if let Some(name) = argument.get_env() {
        more += &format!(" [환경 변수: {}]", name.to_string_lossy());
    }
    more
}

fn told(error: &Error, kind: ContextKind) -> Option<String> {
    match error.get(kind)? {
        ContextValue::String(one) if !one.is_empty() => Some(one.clone()),
        ContextValue::Strings(all) if !all.is_empty() => Some(all.join(", ")),
        ContextValue::StyledStrs(all) if !all.is_empty() => Some(
            all.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", "),
        ),
        ContextValue::StyledStr(one) => Some(one.to_string()),
        _ => None,
    }
}

/// What is wrong with a command that could not be read, and what to write instead.
pub fn wrong(error: &Error) -> String {
    let about = |kind| told(error, kind);
    let which = about(ContextKind::InvalidArg).unwrap_or_else(|| "적은 것".into());
    let value = about(ContextKind::InvalidValue);
    let words = match error.kind() {
        ErrorKind::InvalidSubcommand => format!(
            "'{}' 명령은 없습니다.",
            about(ContextKind::InvalidSubcommand).unwrap_or_default()
        ),
        ErrorKind::MissingSubcommand => "무엇을 할지 이어서 적으세요.".into(),
        ErrorKind::UnknownArgument => format!("'{which}'은(는) 이 명령에서 쓰지 않습니다."),
        ErrorKind::MissingRequiredArgument => format!("빠진 것이 있습니다: {which}."),
        ErrorKind::ArgumentConflict => match about(ContextKind::PriorArg) {
            Some(other) if other != which => {
                format!("{which}와(과) {other}은(는) 함께 쓸 수 없습니다.")
            }
            _ => format!("{which}은(는) 한 번만 쓸 수 있습니다."),
        },
        ErrorKind::InvalidValue | ErrorKind::ValueValidation => match value {
            Some(value) => format!(
                "{which}에 '{value}'은(는) 쓸 수 없습니다.{}",
                because(error)
            ),
            None => format!("{which}에 값을 적으세요."),
        },
        ErrorKind::TooFewValues | ErrorKind::WrongNumberOfValues => {
            format!("{which}에 적은 값의 수가 맞지 않습니다.")
        }
        ErrorKind::TooManyValues => format!("{which}에 적은 값이 너무 많습니다."),
        ErrorKind::InvalidUtf8 => "읽을 수 없는 글자가 들어 있습니다.".into(),
        _ => "명령을 읽지 못했습니다.".into(),
    };
    let instead = [
        ContextKind::SuggestedSubcommand,
        ContextKind::SuggestedArg,
        ContextKind::SuggestedValue,
    ]
    .into_iter()
    .find_map(about)
    .map(|near| format!(" 비슷한 것: {near}."));
    let can = [ContextKind::ValidSubcommand, ContextKind::ValidValue]
        .into_iter()
        .find_map(about)
        .map(|all| format!(" 쓸 수 있는 것: {all}."));
    words + &instead.or(can).unwrap_or_default()
}

/// Our own checks say why in Korean, and of the others only a range can be told.
fn because(error: &Error) -> String {
    let Some(why) = std::error::Error::source(error).map(ToString::to_string) else {
        return String::new();
    };
    if why.chars().any(|letter| ('가'..='힣').contains(&letter)) {
        return format!(" {}.", why.trim_end_matches('.'));
    }
    let range = why.split_once(" is not in ").map(|(_, range)| range);
    match range.and_then(|range| range.split_once("..")) {
        Some((from, to)) if !from.is_empty() && !to.is_empty() => {
            format!(" {from}부터 {}까지 됩니다.", to.trim_start_matches('='))
        }
        _ => String::new(),
    }
}

/// How the command is written, for below what is wrong with it.
pub fn usage(error: &Error) -> Option<String> {
    told(error, ContextKind::Usage).map(|usage| plain_usage(&usage))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::{ArgAction, value_parser};

    fn program() -> Command {
        let option = |name: &'static str| Arg::new(name).long(name).help("무엇인지");
        Command::new("fixture")
            .about("시험")
            .version("1")
            .subcommand_required(true)
            .arg(option("json").global(true).action(ArgAction::SetTrue))
            .subcommand(
                Command::new("begin")
                    .about("시작하기")
                    .arg(Arg::new("what").help("무엇을").required(true))
                    .arg(
                        option("speed")
                            .value_parser(["slow", "fast"])
                            .default_value("slow"),
                    )
                    .arg(option("count").value_parser(value_parser!(u16).range(1..=30)))
                    .arg(
                        option("all")
                            .action(ArgAction::SetTrue)
                            .conflicts_with("count"),
                    ),
            )
    }

    fn said(words: &str) -> String {
        let written = std::iter::once("fixture").chain(words.split_whitespace());
        let error = spoken(program()).try_get_matches_from(written).unwrap_err();
        if error.use_stderr() {
            wrong(&error)
        } else {
            error.to_string()
        }
    }

    #[test]
    fn the_help_has_no_english_of_clap() {
        for help in [
            "--help",
            "-h",
            "begin --help",
            "begin -h",
            "help begin",
            "help",
        ] {
            let told = said(help);
            for english in [
                "Usage",
                "Options",
                "OPTIONS",
                "Commands",
                "COMMAND",
                "Arguments",
                "Print",
                "possible",
                "default",
                "env:",
            ] {
                assert!(!told.contains(english), "{help}: {english}\n{told}");
            }
            assert!(told.contains("쓰는 법: fixture"), "{help}\n{told}");
        }
        let told = said("begin --help");
        assert!(told.contains("fixture begin [옵션] <what>"), "{told}");
        assert!(
            told.contains("[값: slow, fast] [적지 않으면: slow]"),
            "{told}"
        );
    }

    #[test]
    fn what_is_wrong_is_said_with_what_to_write() {
        for (words, expected) in [
            (
                "",
                "무엇을 할지 이어서 적으세요. 쓸 수 있는 것: begin, help.",
            ),
            ("beginn", "'beginn' 명령은 없습니다. 비슷한 것: begin."),
            ("begin", "빠진 것이 있습니다: <what>."),
            (
                "begin a --speed quick",
                "--speed <speed>에 'quick'은(는) 쓸 수 없습니다. 쓸 수 있는 것: slow, fast.",
            ),
            (
                "begin a --speed",
                "--speed <speed>에 값을 적으세요. 쓸 수 있는 것: slow, fast.",
            ),
            (
                "begin a --count 31",
                "--count <count>에 '31'은(는) 쓸 수 없습니다. 1부터 30까지 됩니다.",
            ),
            (
                "begin a --count x",
                "--count <count>에 'x'은(는) 쓸 수 없습니다.",
            ),
            (
                "begin a --all --count 3",
                "--all와(과) --count <count>은(는) 함께 쓸 수 없습니다.",
            ),
            (
                "begin a --everything",
                "'--everything'은(는) 이 명령에서 쓰지 않습니다.",
            ),
        ] {
            assert_eq!(said(words), expected, "{words}");
        }
    }
}
