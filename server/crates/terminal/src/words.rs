//! Words for a person: tables, lists of facts and times.
use chrono::{DateTime, Local, Utc};
use serde_json::Value;

/// How many cells of a terminal the text takes. Korean letters take two.
fn width(text: &str) -> usize {
    text.chars()
        .map(|letter| match letter as u32 {
            0x1100..=0x115f
            | 0x2e80..=0xa4cf
            | 0xac00..=0xd7a3
            | 0xf900..=0xfaff
            | 0xfe30..=0xfe6f
            | 0xff00..=0xff60
            | 0xffe0..=0xffe6
            | 0x1f300..=0x1faff => 2,
            _ => 1,
        })
        .sum()
}

/// Control characters of names and captions never reach the terminal.
pub fn clean(text: &str) -> String {
    text.chars()
        .map(|letter| if letter.is_control() { ' ' } else { letter })
        .collect()
}

/// One value in a few words. Nothing known is `-`.
pub fn text(value: &Value) -> String {
    match value {
        Value::Null => "-".into(),
        Value::Bool(true) => "예".into(),
        Value::Bool(false) => "아니요".into(),
        Value::String(text) if text.is_empty() => "-".into(),
        Value::String(text) => match text.parse::<DateTime<Utc>>() {
            Ok(time) => when(time),
            Err(_) => clean(text),
        },
        other => clean(&other.to_string()),
    }
}

pub fn when(time: DateTime<Utc>) -> String {
    time.with_timezone(&Local)
        .format("%Y-%m-%d %H:%M:%S %:z")
        .to_string()
}

/// Why a file or a connection failed. What the system says is English, so it is only told where
/// we have no words for it.
pub fn why(error: &std::io::Error) -> String {
    use std::io::ErrorKind::*;
    match error.kind() {
        NotFound => "그 자리에 없습니다",
        PermissionDenied => "읽거나 쓸 권한이 없습니다",
        AlreadyExists => "같은 이름의 파일이 있습니다",
        StorageFull | QuotaExceeded => "디스크에 빈 곳이 없습니다",
        ReadOnlyFilesystem => "읽기만 할 수 있는 디스크입니다",
        IsADirectory => "파일이 아니라 폴더입니다",
        InvalidData => "글자로 된 파일이 아닙니다",
        ConnectionRefused => "그 주소에서 답하는 프로그램이 없습니다",
        ConnectionReset | ConnectionAborted | BrokenPipe | UnexpectedEof => "연결이 끊겼습니다",
        HostUnreachable | NetworkUnreachable | NetworkDown => {
            "그 주소까지 가는 네트워크가 없습니다"
        }
        TimedOut => "제때 답이 없었습니다",
        _ => return clean(&error.to_string()),
    }
    .into()
}

pub type Column<'a> = (&'a str, &'a dyn Fn(&Value) -> String);

pub fn table(columns: &[Column], rows: &[Value]) -> String {
    if rows.is_empty() {
        return "없음".into();
    }
    let cells: Vec<Vec<String>> = std::iter::once(
        columns
            .iter()
            .map(|(title, _)| (*title).to_owned())
            .collect(),
    )
    .chain(
        rows.iter()
            .map(|row| columns.iter().map(|(_, cell)| cell(row)).collect()),
    )
    .collect();
    let widths: Vec<usize> = (0..columns.len())
        .map(|column| {
            cells
                .iter()
                .map(|row| width(&row[column]))
                .max()
                .unwrap_or(0)
        })
        .collect();
    cells
        .iter()
        .map(|row| {
            let line: Vec<String> = row
                .iter()
                .zip(&widths)
                .map(|(cell, wide)| format!("{cell}{}", " ".repeat(wide - width(cell))))
                .collect();
            line.join("  ").trim_end().to_owned() + "\n"
        })
        .collect()
}

/// Every known fact on a line of its own, with the names that `--json` uses.
pub fn facts(value: &Value) -> String {
    let mut lines = String::new();
    add(value, "", &mut lines);
    lines
}

fn add(value: &Value, name: &str, lines: &mut String) {
    let below = |part: &str| {
        if name.is_empty() {
            part.to_owned()
        } else {
            format!("{name}.{part}")
        }
    };
    match value {
        Value::Object(fields) => fields
            .iter()
            .for_each(|(key, value)| add(value, &below(key), lines)),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .for_each(|(index, item)| add(item, &below(&index.to_string()), lines)),
        Value::Null => {}
        value => lines.push_str(&format!("{name}: {}\n", text(value))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn columns_line_up_with_korean_letters() {
        let name = |row: &Value| text(&row["name"]);
        let count = |row: &Value| text(&row["count"]);
        assert_eq!(
            table(
                &[("이름", &name), ("장", &count)],
                &[
                    json!({"name":"가나다","count":1}),
                    json!({"name":"ab\n","count":null})
                ]
            ),
            "이름    장\n가나다  1\nab      -\n"
        );
        assert_eq!(table(&[("이름", &name)], &[]), "없음");
    }

    #[test]
    fn a_failure_of_the_system_is_told_in_korean() {
        use std::io::{Error, ErrorKind};
        assert_eq!(why(&ErrorKind::NotFound.into()), "그 자리에 없습니다");
        assert_eq!(why(&Error::other("strange")), "strange");
    }

    #[test]
    fn facts_name_every_known_value() {
        assert_eq!(
            facts(&json!({"a":{"b":[1,{"c":"x"}]},"d":null,"e":true})),
            "a.b.0: 1\na.b.1.c: x\ne: 예\n"
        );
    }
}
