use automerge::transaction::CommitOptions;

use crate::store::{ChangeContext, ChangeKind};

const TAG: &str = "proseframe-change/";
const VERSION: u32 = 1;

/// The record Proseframe writes as the message of each Automerge change a
/// document commits: who made it, what kind it is, and why. The change's
/// own time is Automerge's (`automerge::Change::timestamp`, seconds since
/// the Unix epoch).
///
/// The message is versioned. Its first line is `proseframe-change/1`, and
/// each line after it is a `key=value` pair (`author`, `kind`, `reason`)
/// whose value writes a backslash as `\\` and a line break as `\n`. A
/// later version only adds keys, so a reader decodes the keys it knows
/// from any version. A message without
/// the first line was written before the record existed (by Proseframe
/// 0.2, or by an application through Automerge's own API): it
/// decodes as a legacy record whose reason is the whole message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ChangeRecord {
    /// The record's version: 0 for a legacy message or none.
    pub version: u32,
    /// The person the application said made the change.
    pub author: Option<String>,
    /// The kind of change, when this build knows the name.
    pub kind: Option<ChangeKind>,
    /// Why: the edit's reason, the profile's reason for typing, or a
    /// legacy message.
    pub reason: Option<String>,
}

impl ChangeRecord {
    /// The record an Automerge change's message holds.
    pub fn decode(message: Option<&str>) -> ChangeRecord {
        let Some(message) = message else {
            return ChangeRecord::default();
        };
        let (first, rest) = message.split_once('\n').unwrap_or((message, ""));
        let version = first
            .strip_prefix(TAG)
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|v| *v > 0);
        let Some(version) = version else {
            return ChangeRecord {
                reason: Some(message.to_owned()),
                ..ChangeRecord::default()
            };
        };
        let mut record = ChangeRecord {
            version,
            ..ChangeRecord::default()
        };
        for line in rest.split('\n') {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = unescape(value);
            match key {
                "author" => record.author = Some(value),
                "kind" => record.kind = ChangeKind::from_name(&value),
                "reason" => record.reason = Some(value),
                _ => {}
            }
        }
        record
    }

    /// The record of `change`.
    pub fn of(change: &automerge::Change) -> ChangeRecord {
        ChangeRecord::decode(change.message())
    }
}

pub(super) fn encode(context: &ChangeContext) -> String {
    let mut out = format!("{TAG}{VERSION}");
    let kind = context.kind.map(|k| k.as_str().to_owned());
    for (key, value) in [
        ("author", context.author.as_ref()),
        ("kind", kind.as_ref()),
        ("reason", context.reason.as_ref()),
    ] {
        if let Some(value) = value {
            out.push('\n');
            out.push_str(key);
            out.push('=');
            out.push_str(&escape(value));
        }
    }
    out
}

pub(super) fn options(context: &ChangeContext) -> CommitOptions {
    let mut options = CommitOptions::default();
    options.set_message(encode(context));
    if let Some(ms) = context.time_ms {
        options.set_time(ms.div_euclid(1000));
    }
    options
}

fn escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\n', "\\n")
}

fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}
