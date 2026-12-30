//! Everything that clap says, in the language of the program: its headings, its own options, what
//! is wrong with a command, and the explanations of our commands, which stand there in English.
use clap::{
    Arg, Command, Error,
    builder::StyledStr,
    error::{ContextKind, ContextValue, ErrorKind},
};
use muselens_language::{Language, say, translated};

/// The program with a help that is in one language throughout.
pub fn spoken(mut program: Command) -> Command {
    program.build();
    speak(program)
}

fn speak(command: Command) -> Command {
    let command = command.mut_args(argument);
    let usage = command.clone().render_usage().to_string();
    let about = command.get_about().map(explained).unwrap_or_default();
    let long = command.get_long_about().map(explained);
    let command = match long {
        Some(long) => command.long_about(long),
        None => command,
    };
    command
        .about(about)
        .help_template(say!(
            "{before-help}{about-with-newline}\nUsage: {usage}\n\n{all-args}{after-help}"
        ))
        .subcommand_help_heading(say!("Commands"))
        .override_usage(plain_usage(&usage))
        .mut_subcommands(|below| {
            // clap writes this one, with a copy of every other command below it.
            if below.get_name() == "help" {
                below.about(say!("Show the help of a command"))
            } else {
                speak(below)
            }
        })
}

/// An explanation of ours. clap takes the last full stop away from a short one.
fn explained(words: &StyledStr) -> String {
    let words = words.to_string();
    let parts = words.split("\n\n").map(|part| {
        translated(part).map(str::to_owned).or_else(|| {
            let whole = translated(&format!("{part}."))?;
            Some(whole.trim_end_matches('.').to_owned())
        })
    });
    let parts: Option<Vec<_>> = parts.collect();
    parts.map_or(words.clone(), |parts| parts.join("\n\n"))
}

/// The explanations of a program that have no translation, for its tests.
pub fn untranslated(program: &Command) -> Vec<String> {
    let mut program = program.clone();
    program.build();
    let mut missing = Vec::new();
    look(&program, &mut missing);
    missing
}

fn look(command: &Command, missing: &mut Vec<String>) {
    let mut told: Vec<&StyledStr> = Vec::new();
    told.extend(
        command
            .get_about()
            .into_iter()
            .chain(command.get_long_about()),
    );
    let options = command.get_arguments();
    for option in options.filter(|one| !["help", "version"].contains(&one.get_id().as_str())) {
        told.extend(option.get_help().into_iter().chain(option.get_long_help()));
    }
    // Another language than English has other words for each of them.
    let same = told
        .into_iter()
        .filter(|words| explained(words) == words.to_string());
    missing.extend(same.map(ToString::to_string));
    for below in command
        .get_subcommands()
        .filter(|one| one.get_name() != "help")
    {
        look(below, missing);
    }
}

fn plain_usage(usage: &str) -> String {
    usage
        .trim_start_matches("Usage:")
        .trim()
        .replace("[OPTIONS]", say!("[options]"))
        .replace("<COMMAND>", say!("<command>"))
        .replace("[COMMAND]", say!("[command]"))
}

fn argument(argument: Arg) -> Arg {
    let argument = match argument.get_id().as_str() {
        "help" => argument.help(say!("Show help")).long_help(None),
        "version" => argument.help(say!("Show the version")),
        _ => argument,
    };
    let heading = if argument.is_positional() {
        say!("Arguments")
    } else {
        say!("Options")
    };
    let more = more(&argument);
    let with = |words: &StyledStr| format!("{}{more}", explained(words));
    let help = argument.get_help().map(with);
    let long = argument.get_long_help().map(with);
    let argument = match long {
        Some(long) => argument.long_help(long),
        None => argument,
    };
    let units: Vec<_> = argument.get_value_names().unwrap_or_default().to_vec();
    let argument =
        match units.iter().any(|unit| translated(unit).is_some()) {
            true => argument.value_names(units.iter().map(|unit| {
                translated(unit).map_or_else(|| unit.clone(), clap::builder::Str::from)
            })),
            false => argument,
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
            Some(help) => format!("{}({})", value.get_name(), explained(help)),
            None => value.get_name().to_owned(),
        })
        .collect();
    if !values.is_empty() {
        more += &say!(" [values: {values}]", values = values.join(", "));
    }
    let usual: Vec<_> = argument
        .get_default_values()
        .iter()
        .map(|value| value.to_string_lossy())
        .collect();
    if !usual.is_empty() {
        more += &say!(" [when left out: {values}]", values = usual.join(" "));
    }
    if let Some(name) = argument.get_env() {
        more += &say!(
            " [environment variable: {name}]",
            name = name.to_string_lossy()
        );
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
    let which = about(ContextKind::InvalidArg).unwrap_or_else(|| say!("What was written").into());
    let value = about(ContextKind::InvalidValue);
    let words = match error.kind() {
        ErrorKind::InvalidSubcommand => say!(
            "There is no command '{name}'.",
            name = about(ContextKind::InvalidSubcommand).unwrap_or_default()
        ),
        ErrorKind::MissingSubcommand => say!("Write what to do after it.").into(),
        ErrorKind::UnknownArgument => say!("This command does not take '{which}'.", which),
        ErrorKind::MissingRequiredArgument => say!("Something is missing: {which}.", which),
        ErrorKind::ArgumentConflict => match about(ContextKind::PriorArg) {
            Some(other) if other != which => {
                say!("{which} and {other} cannot be used together.", which, other)
            }
            _ => say!("{which} can be used only once.", which),
        },
        ErrorKind::InvalidValue | ErrorKind::ValueValidation => match value {
            Some(value) => say!(
                "{which} cannot be '{value}'.{because}",
                because = because(error),
                which,
                value
            ),
            None => say!("{which} needs a value.", which),
        },
        ErrorKind::TooFewValues | ErrorKind::WrongNumberOfValues => {
            say!("{which} has a wrong number of values.", which)
        }
        ErrorKind::TooManyValues => say!("{which} has too many values.", which),
        ErrorKind::InvalidUtf8 => say!("There are characters that cannot be read.").into(),
        _ => say!("The command could not be read.").into(),
    };
    let instead = [
        ContextKind::SuggestedSubcommand,
        ContextKind::SuggestedArg,
        ContextKind::SuggestedValue,
    ]
    .into_iter()
    .find_map(about)
    .map(|near| say!(" Did you mean: {near}?", near));
    let can = [ContextKind::ValidSubcommand, ContextKind::ValidValue]
        .into_iter()
        .find_map(about)
        .map(|all| say!(" Possible: {all}.", all));
    words + &instead.or(can).unwrap_or_default()
}

/// Our own checks say why in the language of the program, and of the others only a range can be
/// told in Korean.
fn because(error: &Error) -> String {
    let Some(why) = std::error::Error::source(error).map(ToString::to_string) else {
        return String::new();
    };
    let range = why.split_once(" is not in ").map(|(_, range)| range);
    match range.and_then(|range| range.split_once("..")) {
        Some((from, to)) if !from.is_empty() && !to.is_empty() => {
            say!(
                " It can be {from} to {to}.",
                to = to.trim_start_matches('='),
                from
            )
        }
        _ if muselens_language::spoken() == Language::English
            || why.chars().any(|letter| ('가'..='힣').contains(&letter)) =>
        {
            format!(" {}.", why.trim_end_matches('.'))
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
