//! The text of the file: a fresh one with comments, and a change to one the user has had their hands on.

use std::ops::Range;

use toml::Value;
use toml::de::{DeTable, DeValue};

use super::parse;
use crate::{Replacement, Settings};

const HEADER: &str = "\
# Dhvani's settings. Dhvani writes here what you choose in its menu.
# What you add by hand stays. A value Dhvani cannot read is ignored, and the usual one is used.
";

const EXAMPLE: &str = "\
# Words to write differently from how they are heard, one block each:
# [[replacements]]
# from = \"git hub\"
# to = \"GitHub\"
";

/// The settings that are one `key = value` line, in the order of a fresh file, each with what a person needs to
/// know about it.
const KEYS: [(&str, &str); 9] = [
    (
        "languages",
        "# The languages you speak, by their codes: \"en\" English, \"te\" Telugu, \"hi\" Hindi.\n",
    ),
    (
        "forced",
        "# \"auto\" tells them apart. A code, such as \"en\", writes everything in that one language.\n",
    ),
    (
        "hotkey",
        "# Hold to talk, tap twice for hands-free. One key alone, \"RightOption\", \"RightControl\" or \"Fn\",\n\
         # or keys joined by \"+\", such as \"Alt+Shift+Space\".\n",
    ),
    ("microphone", "# \"auto\", or a microphone's id.\n"),
    (
        "mixing",
        "# \"off\": one language per dictation. \"by_pause\": a language for each stretch between pauses.\n\
         # \"within_sentence\": also English words inside a Telugu or Hindi sentence, where supported.\n",
    ),
    (
        "dictionary",
        "# Names and jargon to favour, such as [\"Kalamkari\", \"Dhvani\"].\n",
    ),
    ("remove_fillers", "# Drop \"um\" and \"uh\" from English.\n"),
    (
        "restore_clipboard",
        "# Put back what you had copied, after pasting.\n",
    ),
    ("launch_at_login", "# Start Dhvani when you log in.\n"),
];

fn value_of(settings: &Settings, key: &str) -> Value {
    let text = |text: &str| Value::String(text.to_owned());
    match key {
        "languages" => Value::Array(
            settings
                .languages
                .iter()
                .map(|lang| text(lang.code()))
                .collect(),
        ),
        "forced" => text(settings.forced.as_ref().map_or("auto", |lang| lang.code())),
        "hotkey" => text(&settings.hotkey.to_string()),
        "microphone" => text(match &settings.microphone {
            crate::MicChoice::Auto => "auto",
            crate::MicChoice::Device(id) => id,
        }),
        "mixing" => text(match settings.mixing {
            crate::Mixing::Off => "off",
            crate::Mixing::ByPause => "by_pause",
            crate::Mixing::WithinSentence => "within_sentence",
        }),
        "dictionary" => Value::Array(settings.dictionary.iter().map(|word| text(word)).collect()),
        "remove_fillers" => Value::Boolean(settings.remove_fillers),
        "restore_clipboard" => Value::Boolean(settings.restore_clipboard),
        _ => Value::Boolean(settings.launch_at_login),
    }
}

fn blocks(replacements: &[Replacement]) -> String {
    let quoted = |text: &str| Value::String(text.to_owned()).to_string();
    replacements
        .iter()
        .map(|rule| {
            format!(
                "\n[[replacements]]\nfrom = {}\nto = {}\n",
                quoted(&rule.from),
                quoted(&rule.to)
            )
        })
        .collect()
}

/// A fresh file.
pub fn render(settings: &Settings) -> String {
    let mut text = HEADER.to_owned();
    for (key, comment) in KEYS {
        text.push('\n');
        text.push_str(comment);
        text.push_str(&format!("{key} = {}\n", value_of(settings, key)));
    }
    text.push('\n');
    text.push_str(EXAMPLE);
    text.push_str(&blocks(&settings.replacements));
    text
}

/// `old` with the values of `settings` in it. Only what differs is touched, so comments, unknown keys, and even
/// a value that Dhvani cannot read stay, until the user changes that very setting in the menu.
///
/// `old` should be TOML. When it is not, or cannot be changed piece by piece, the result is written afresh.
pub fn update(old: &str, settings: &Settings) -> String {
    let body = old.strip_prefix('\u{FEFF}').unwrap_or(old);
    let windows = body.contains("\r\n");
    let body = body.replace("\r\n", "\n");
    let have = parse(&body).settings;
    if have == *settings {
        return old.to_owned();
    }
    // What a file can hold: no empty rule, no language twice.
    let wanted = parse(&render(settings)).settings;
    let new = splice(&body, &have, settings)
        .filter(|new| parse(new).settings == wanted)
        .or_else(|| merge(&body, settings).filter(|new| parse(new).settings == wanted))
        .unwrap_or_else(|| render(settings));
    if windows {
        new.replace('\n', "\r\n")
    } else {
        new
    }
}

/// Changes the values in place.
fn splice(body: &str, have: &Settings, want: &Settings) -> Option<String> {
    let table = DeTable::parse(body).ok()?;
    let table = table.get_ref();
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut added = String::new();
    for (key, comment) in KEYS {
        let new = value_of(want, key);
        if value_of(have, key) == new {
            continue;
        }
        match table.iter().find(|(name, _)| name.get_ref() == key) {
            Some((name, value)) if value.span().start >= name.span().end => {
                edits.push((value.span(), new.to_string()));
            }
            // Written as a table, which no setting here is.
            Some(_) => return None,
            None => added.push_str(&format!("\n{comment}{key} = {new}\n")),
        }
    }
    let headers = headers(body, table);

    let mut appended = String::new();
    if have.replacements != want.replacements {
        match table
            .iter()
            .find(|(name, _)| name.get_ref() == "replacements")
        {
            // `replacements = [ ... ]`
            Some((name, value)) if value.span().start >= name.span().end => {
                let list = want
                    .replacements
                    .iter()
                    .map(|rule| {
                        let mut pair = toml::Table::new();
                        pair.insert("from".into(), Value::String(rule.from.clone()));
                        pair.insert("to".into(), Value::String(rule.to.clone()));
                        Value::Table(pair)
                    })
                    .collect();
                edits.push((value.span(), Value::Array(list).to_string()));
            }
            // `[[replacements]]` blocks. One that is still wanted stays as the user wrote it, comments and all, and
            // so does one that is not a rule yet. The others go, and new rules come at the end.
            Some((_, value)) => {
                let mut wanted = want.replacements.iter().peekable();
                for block in value.get_ref().as_array()?.iter() {
                    let field = |name: &str| {
                        let value = block.get_ref().as_table()?.get(name)?;
                        value.get_ref().as_str()
                    };
                    let (Some(from), Some(to)) = (field("from"), field("to")) else {
                        continue;
                    };
                    let kept = wanted.next_if(|rule| rule.from == from && rule.to == to);
                    if from.trim().is_empty() || kept.is_some() {
                        continue;
                    }
                    let start = line_start(body, block.span().start);
                    let next = headers
                        .iter()
                        .copied()
                        .find(|&at| at >= block.span().end)
                        .unwrap_or(body.len());
                    edits.push((
                        start..without_trailing_comments(body, start, next),
                        String::new(),
                    ));
                }
                appended = blocks(&wanted.cloned().collect::<Vec<_>>());
            }
            None => appended = blocks(&want.replacements),
        }
    }

    // Lines that are not there yet go above the first `[table]`, or they would belong to it.
    if !added.is_empty() {
        let at = headers.first().copied().unwrap_or(body.len());
        if !body[..at].is_empty() && !body[..at].ends_with('\n') {
            added.insert(0, '\n');
        }
        if at < body.len() {
            added.push('\n');
        }
        edits.push((at..at, added));
    }

    // From the end, so that the places still fit.
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    let mut new = body.to_owned();
    for (range, text) in edits.into_iter().rev() {
        new.replace_range(range, &text);
    }
    if !appended.is_empty() {
        new.truncate(new.trim_end().len());
        if !new.is_empty() {
            new.push('\n');
        }
        new.push_str(&appended);
    }
    Some(new)
}

/// The last resort before writing afresh: every key stays, the comments do not.
fn merge(body: &str, settings: &Settings) -> Option<String> {
    let mut table: toml::Table = body.parse().ok()?;
    for (key, _) in KEYS {
        table.insert(key.into(), value_of(settings, key));
    }
    table.remove("replacements");
    let rest = toml::to_string(&table).ok()?;
    Some(format!(
        "{HEADER}\n{rest}{}",
        blocks(&settings.replacements)
    ))
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |newline| newline + 1)
}

/// Where each `[table]` or `[[block]]` line starts.
fn headers(body: &str, table: &DeTable<'_>) -> Vec<usize> {
    // A line inside a value that runs over several may start with "[" too.
    let mut values = Vec::new();
    value_spans(table, &mut values);
    let mut at = 0;
    let mut headers = Vec::new();
    for line in body.split_inclusive('\n') {
        if line.trim_start().starts_with('[') && !values.iter().any(|span| span.contains(&at)) {
            headers.push(at);
        }
        at += line.len();
    }
    headers
}

/// The places of everything written as `key = value`.
fn value_spans(table: &DeTable<'_>, out: &mut Vec<Range<usize>>) {
    for (name, value) in table {
        if value.span().start >= name.span().end {
            out.push(value.span());
            continue;
        }
        match value.get_ref() {
            DeValue::Table(inner) => value_spans(inner, out),
            DeValue::Array(list) => {
                for entry in list.iter() {
                    if let DeValue::Table(inner) = entry.get_ref() {
                        value_spans(inner, out);
                    }
                }
            }
            _ => {}
        }
    }
}

/// The end of a block without the comments and empty lines that close it: they speak of what comes next.
fn without_trailing_comments(body: &str, start: usize, end: usize) -> usize {
    let mut end = end;
    while end > start {
        let line = line_start(body, end - 1);
        let text = body[line..end].trim();
        if line == start || !(text.is_empty() || text.starts_with('#')) {
            break;
        }
        end = line;
    }
    end
}
