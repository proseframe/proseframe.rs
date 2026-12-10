use crate::model::common;

use crate::model::common::inline as inline_common;

use std::collections::BTreeMap;

use common::sync;
use inline_common::check_inline;
use proseframe::model::testing;
use proseframe::model::{
    AttrKind, AttrSpec, Document, InlineFault, InlineFragment, InlineSpec, MarkSpec, ModelError,
    Payload, Range, Schema, SchemaError, TokenRole, WhenEmpty,
};

fn add_runs_types(schema: &mut Schema, member: InlineSpec) {
    schema
        .add_mark(MarkSpec::flag("image").group("inline").atomic())
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("ig")
                .group("inline")
                .attr(AttrSpec::new("tone", AttrKind::Str).with_default(""))
                .content("text*")
                .unwrap(),
        )
        .unwrap();
    schema
        .add_inline(member.content("image text*").unwrap())
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("group")
                .group("inline")
                .content("(text* member)+")
                .unwrap(),
        )
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("req")
                .group("inline")
                .attr(AttrSpec::new("id", AttrKind::Str))
                .content("text*")
                .unwrap(),
        )
        .unwrap();
}

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    add_runs_types(&mut schema, InlineSpec::container("member"));
    schema
}

fn schema_keeping_members() -> Schema {
    let mut schema = Schema::builtin();
    add_runs_types(
        &mut schema,
        InlineSpec::container("member").when_empty(WhenEmpty::Keep),
    );
    schema
}

fn oracle(file: &str) -> String {
    let path = format!(
        "{}/tests/engine/oracle/{file}",
        std::env::var("CARGO_MANIFEST_DIR").unwrap()
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn section(out: &str, n: usize) -> Vec<String> {
    let head = format!("## {n}.");
    out.lines()
        .skip_while(|l| !l.starts_with(&head))
        .skip(1)
        .take_while(|l| !l.starts_with("## ") && !l.starts_with("# end"))
        .filter(|l| !l.starts_with('#') || l.starts_with("###"))
        .map(str::to_owned)
        .collect()
}

fn renamed(s: &str) -> String {
    s.replace("hard_break", "hard-break")
}

#[test]
fn a_type_with_a_content_expression_is_checked_when_declared() {
    let mut schema = Schema::builtin();
    let early = schema.add_inline(
        InlineSpec::container("group")
            .content("(text* member)+")
            .unwrap(),
    );
    assert!(
        matches!(&early, Err(SchemaError::InvalidContent { name, reason, .. })
            if name == "group" && reason == "No inline type or group 'member' found"),
        "{early:?}"
    );
    schema.add_mark(MarkSpec::flag("image").atomic()).unwrap();
    schema
        .add_inline(
            InlineSpec::container("member")
                .content("image text*")
                .unwrap(),
        )
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("group")
                .content("(text* member)+")
                .unwrap(),
        )
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("nest")
                .content("(text | nest)*")
                .unwrap(),
        )
        .unwrap();
    let dead = schema.add_inline(InlineSpec::container("word").content("text+").unwrap());
    assert!(
        matches!(&dead, Err(SchemaError::InvalidContent { reason, .. }) if reason.starts_with("Only types")),
        "{dead:?}"
    );
    assert!(
        schema.inline("word").is_none(),
        "a refused type is not added"
    );
    assert!(matches!(
        InlineSpec::container("x").content("(text"),
        Err(SchemaError::InvalidContent { reason, .. }) if reason == "Missing closing paren"
    ));
    for name in ["text", "hard-break"] {
        assert_eq!(
            schema.add_inline(InlineSpec::container(name)),
            Err(SchemaError::InvalidName(name.to_owned()))
        );
    }
    assert!(matches!(
        schema.add_mark(MarkSpec::flag("bold-ish").group("inline")),
        Err(SchemaError::InvalidSpec { .. })
    ));
}

#[test]
fn groups_resolve_when_matched_so_a_later_member_matches() {
    let mut schema = Schema::builtin();
    schema
        .add_inline(
            InlineSpec::container("phrase")
                .group("span")
                .content("(text | span)*")
                .unwrap(),
        )
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("emphasis")
                .group("span")
                .content("text*")
                .unwrap(),
        )
        .unwrap();
    let phrase = schema.content_match("phrase").unwrap();
    assert!(
        phrase
            .match_types(["text", "emphasis", "phrase"])
            .unwrap()
            .valid_end()
    );
    assert!(phrase.match_type("hard-break").is_none());
    assert!(schema.content_match("nothing").is_none());
    assert!(
        schema
            .add_inline(InlineSpec::container("free"))
            .map(|s| s.content_match("free").is_none())
            .unwrap(),
        "a type with no expression holds anything and is never checked"
    );
}

#[test]
fn expressions_parse_and_fail_as_prosemirror_parses_them() {
    let out = oracle("content/content-out.txt");
    let mut seen = 0;
    for line in section(&out, 1) {
        let line = line.trim_start();
        let Some(rest) = line.strip_prefix('"') else {
            continue;
        };
        let (expr, result) = rest.split_once('"').expect("a quoted expression");
        let pm_ok = result.trim_start().starts_with("ok");
        let expr = renamed(expr);
        let mut schema = schema();
        if result.contains("with a type named foo-bar") {
            schema
                .add_inline(InlineSpec::container("foo-bar").group("inline"))
                .unwrap();
            let ours = add_probe(&mut schema, &expr);
            assert!(!pm_ok && ours.is_ok(), "{expr}: {ours:?}");
            seen += 1;
            continue;
        }
        let ours = add_probe(&mut schema, &expr);
        let expected = pm_ok && expr != "paragraph";
        assert_eq!(
            ours.is_ok(),
            expected,
            "{expr:?}: ProseMirror {result}, here {ours:?}"
        );
        seen += 1;
    }
    assert_eq!(seen, 52, "every row of §1");
}

fn add_probe(schema: &mut Schema, expr: &str) -> Result<(), SchemaError> {
    let spec = InlineSpec::container("probe")
        .group("inline")
        .content(expr)?;
    schema.add_inline(spec).map(|_| ())
}

#[test]
fn sequences_match_as_prosemirror_matches_them() {
    let out = oracle("content/content-out.txt");
    let schema = schema();
    let mut expr = None;
    let mut seen = 0;
    for line in section(&out, 2) {
        if line.starts_with("      ") {
            let (seq, result) = line.trim().rsplit_once('=').expect("seq=result");
            let types: Vec<String> = if seq == "()" {
                Vec::new()
            } else {
                seq.split(' ').map(renamed).collect()
            };
            let parsed = expr.as_ref().expect("an expression first");
            let here = proseframe::model::ContentExpr::start(parsed, &schema)
                .match_types(types.iter().map(String::as_str));
            let ours = match here {
                None => "-",
                Some(m) if m.valid_end() => "valid",
                Some(_) => "open",
            };
            assert_eq!(ours, result, "{seq} under {}", parsed.source());
            seen += 1;
        } else if !line.trim().is_empty() {
            expr = Some(schema.parse_content(&renamed(line.trim())).unwrap());
        }
    }
    assert_eq!(seen, 8 * 20, "every cell of §2");
}

fn can_replace(
    schema: &Schema,
    family: &str,
    children: &[String],
    from: usize,
    to: usize,
    with: &[String],
) -> bool {
    let all = children[..from].iter().chain(with).chain(&children[to..]);
    schema
        .content_match(family)
        .unwrap()
        .match_types(all.map(String::as_str))
        .is_some_and(|m| m.valid_end())
}

fn node_of(header: &str) -> (&'static str, Vec<String>) {
    let name = header.trim_start_matches("### ");
    let family = match name.split('(').next().unwrap() {
        "g" => "group",
        "m" => "member",
        "ig" => "ig",
        other => panic!("{other}"),
    };
    let list = &header[header.rfind('[').unwrap() + 1..header.rfind(']').unwrap()];
    let children = list
        .split(',')
        .map(|t| t.trim_matches('"').to_owned())
        .filter(|t| !t.is_empty())
        .collect();
    (family, children)
}

#[test]
fn replacements_are_allowed_where_prosemirror_allows_them() {
    let out = oracle("content/content-out.txt");
    let schema = schema();
    let mut node = None;
    let mut seen = 0;
    for line in section(&out, 3) {
        if line.starts_with("###") {
            node = Some(node_of(&line));
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }
        let (family, children) = node.as_ref().expect("a node first");
        let mut cells = line.split_whitespace();
        let (from, to) = cells.next().unwrap().split_once("..").unwrap();
        let (from, to): (usize, usize) = (from.parse().unwrap(), to.parse().unwrap());
        for cell in cells {
            let (what, pm) = cell.split_once('=').unwrap();
            let with: Vec<String> = match what {
                "canReplace(empty)" => Vec::new(),
                ty => vec![renamed(ty)],
            };
            let ours = can_replace(&schema, family, children, from, to, &with);
            assert_eq!(
                ours.to_string(),
                pm,
                "{family} {children:?} {from}..{to} {what}"
            );
            seen += 1;
        }
    }
    assert_eq!(seen, 24 * 6, "every cell of §3");
}

#[test]
fn several_children_are_allowed_where_prosemirror_allows_them() {
    let out = oracle("content/content-out.txt");
    let schema = schema();
    let headers: Vec<String> = section(&out, 3)
        .into_iter()
        .filter(|l| l.starts_with("###"))
        .collect();
    let mut node = None;
    let mut seen = 0;
    for line in section(&out, 4) {
        if let Some(name) = line.strip_prefix("### ") {
            let header = headers.iter().find(|h| h[4..].starts_with(name)).unwrap();
            node = Some(node_of(header));
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }
        let (family, children) = node.as_ref().expect("a node first");
        let (at, cells) = line
            .trim()
            .strip_prefix("at ")
            .unwrap()
            .split_once(": ")
            .unwrap();
        let at: usize = at.parse().unwrap();
        let mut rest = cells;
        while let Some(open) = rest.find('[') {
            let close = rest.find(']').unwrap();
            let with: Vec<String> = rest[open + 1..close].split(", ").map(renamed).collect();
            let value = rest[close + 2..].split_whitespace().next().unwrap();
            let ours = can_replace(&schema, family, children, at, at, &with);
            assert_eq!(ours.to_string(), value, "{family} at {at} with {with:?}");
            rest = &rest[close + 1..];
            seen += 1;
        }
    }
    assert_eq!(seen, 6 * 4 + 6 * 3 + 6 * 2, "every cell of §4");
}

fn doc_b_with(schema: Schema) -> Document {
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "abcd").unwrap();
    let member = |text: &str| {
        InlineFragment::new()
            .atom("image", Payload::new().with("text", "img"))
            .text(text)
    };
    let content = InlineFragment::new()
        .text("s")
        .inline("member", BTreeMap::new(), member("x"))
        .inline("member", BTreeMap::new(), member(""));
    d.insert_inline_with(3, "group", &BTreeMap::new(), &content)
        .unwrap();
    testing::without_history(&mut d)
}

fn doc_b() -> Document {
    doc_b_with(schema())
}

fn show(d: &Document) -> String {
    let block = d.block(0).unwrap();
    let text = d.block_text(0).unwrap_or_default();
    let mut out = String::new();
    for (k, ch) in text.chars().enumerate() {
        let pos = block.range.start + 1 + k;
        match d.inline_token_at(pos) {
            Some(token) if !token.paired => out.push('¦'),
            Some(token) => {
                out.push(if token.role == TokenRole::Open {
                    '['
                } else {
                    ']'
                });
                out.push(token.id.family().chars().next().unwrap());
            }
            None if d.is_atom_at(pos) => out.push('◆'),
            None => out.push(ch),
        }
    }
    out
}

const DOC_B: &str = "ab[gs[m◆x]m[m◆]m]gcd";

#[test]
fn a_node_with_content_goes_in_as_one_undo_entry() {
    let mut d = testing::fresh_with_schema(schema());
    d.insert(1, "abcd").unwrap();
    d.close_history();
    let member = InlineFragment::new()
        .atom("image", Payload::new())
        .text("x");
    let content = InlineFragment::new()
        .text("s")
        .inline("member", BTreeMap::new(), member);
    let id = d
        .insert_inline_with(3, "group", &BTreeMap::new(), &content)
        .unwrap();
    assert_eq!(show(&d), "ab[gs[m◆x]m]gcd");
    let node = d.inline(&id).unwrap();
    assert_eq!((node.open, node.close), (3, 9));
    assert!(d.inline_content_valid(&node));
    check_inline(&d);
    d.undo().unwrap();
    assert_eq!(show(&d), "abcd");
    d.redo().unwrap();
    assert_eq!(show(&d), "ab[gs[m◆x]m]gcd");
    check_inline(&d);
}

#[test]
fn a_new_node_must_hold_what_its_type_takes() {
    let mut d = testing::fresh_with_schema(schema());
    d.insert(1, "abcd").unwrap();
    assert!(matches!(
        d.insert_inline(3, "group", &BTreeMap::new()),
        Err(ModelError::InlineContent { family, id: None }) if family == "group"
    ));
    let bare =
        InlineFragment::new().inline("member", BTreeMap::new(), InlineFragment::new().text("x"));
    assert!(matches!(
        d.insert_inline_with(3, "group", &BTreeMap::new(), &bare),
        Err(ModelError::InlineContent { family, id: None }) if family == "member"
    ));
    assert!(matches!(
        d.insert_inline(3, "req", &BTreeMap::new()),
        Err(ModelError::Schema(SchemaError::MissingAttr { .. }))
    ));
    d.insert_inline(3, "ig", &BTreeMap::new()).unwrap();
    d.insert_inline_with(
        1,
        "member",
        &BTreeMap::new(),
        &InlineFragment::new().atom("image", Payload::new()),
    )
    .unwrap();
    assert_eq!(show(&d), "[m◆]mab[i]icd");
    check_inline(&d);
}

#[test]
fn text_is_allowed_where_prosemirror_allows_it() {
    let out = oracle("inline/inline-out.txt");
    let d = doc_b();
    assert_eq!(show(&d), DOC_B);
    let rows: Vec<String> = section(&out, 1)
        .into_iter()
        .skip_while(|l| !l.starts_with("### doc B"))
        .skip(1)
        .take_while(|l| !l.starts_with("###"))
        .filter(|l| l.contains("canReplaceWith(text)="))
        .collect();
    assert_eq!(rows.len(), 15);
    for row in rows {
        let pos: usize = row.split_whitespace().next().unwrap().parse().unwrap();
        let pm = row.contains("canReplaceWith(text)=true");
        assert_eq!(d.inline_content_allows(pos, "text"), pm, "at {pos}");
    }
}

#[test]
fn text_typed_where_the_expression_takes_none_is_refused() {
    let mut d = doc_b();
    for (pos, family) in [(6, "member"), (10, "member"), (12, "group")] {
        assert!(
            matches!(&d.insert(pos, "z"), Err(ModelError::InlineContent { family: f, id: Some(_) }) if f == family),
            "at {pos}"
        );
        assert!(matches!(
            d.replace(pos..pos, "z"),
            Err(ModelError::InlineContent { .. })
        ));
        assert_eq!(show(&d), DOC_B, "nothing changed");
    }
    for pos in [4, 5, 7, 8, 9, 11] {
        assert!(d.inline_content_allows(pos, "text"), "at {pos}");
    }
    d.insert(9, "z").unwrap();
    d.insert(7, "z").unwrap();
    assert_eq!(show(&d), "ab[gs[m◆zx]mz[m◆]m]gcd");
    check_inline(&d);
}

#[test]
fn a_line_break_is_a_child_of_its_own() {
    let mut d = testing::fresh_with_schema(schema());
    d.insert(1, "ab").unwrap();
    let id = d
        .insert_inline_with(2, "ig", &BTreeMap::new(), &InlineFragment::new().text("xy"))
        .unwrap();
    for pos in [3, 4, 5] {
        assert!(
            matches!(d.insert(pos, "\n"), Err(ModelError::InlineContent { .. })),
            "at {pos}"
        );
    }
    assert!(!d.inline_content_allows(4, "hard-break"));
    d.insert(4, "z").unwrap();
    assert_eq!(d.inline(&id).unwrap().close, 6);
}

#[test]
fn an_atom_goes_only_where_the_expression_takes_it() {
    let mut d = doc_b();
    let refused = |d: &mut Document, pos: usize| {
        matches!(
            d.insert_atom(pos, "image", &Payload::new()),
            Err(ModelError::InlineContent { .. })
        )
    };
    assert!(refused(&mut d, 7));
    assert!(refused(&mut d, 6));
    assert!(refused(&mut d, 4));
    assert!(!d.inline_content_allows(7, "image"));
    assert!(d.inline_content_allows(5, "member"));
    assert!(!d.inline_content_allows(5, "group"));
    assert_eq!(show(&d), DOC_B);
    d.insert_atom(1, "image", &Payload::new()).unwrap();
    assert_eq!(show(&d), format!("◆{DOC_B}"));
}

#[test]
fn a_node_goes_only_where_its_parent_takes_it() {
    let mut d = doc_b();
    let member = InlineFragment::new().atom("image", Payload::new());
    let group = InlineFragment::new().inline("member", BTreeMap::new(), member.clone());
    assert!(matches!(
        d.insert_inline_with(4, "group", &BTreeMap::new(), &group),
        Err(ModelError::InlineContent { family, id: Some(_) }) if family == "group"
    ));
    d.insert_inline_with(9, "member", &BTreeMap::new(), &member)
        .unwrap();
    assert_eq!(show(&d), "ab[gs[m◆x]m[m◆]m[m◆]m]gcd");
    check_inline(&d);
}

#[test]
fn a_wrap_must_make_content_both_types_take() {
    let mut d = testing::fresh_with_schema(schema());
    d.insert(1, "abcd").unwrap();
    assert!(matches!(
        d.wrap_inline(2..4, "member", &BTreeMap::new()),
        Err(ModelError::InlineContent { family, id: None }) if family == "member"
    ));
    let ig = d.wrap_inline(2..4, "ig", &BTreeMap::new()).unwrap();
    assert_eq!(show(&d), "a[ibc]id");
    let node = d.inline(&ig).unwrap();
    d.insert_atom(node.open + 1, "image", &Payload::new())
        .expect_err("an `ig` takes no image");
    check_inline(&d);
}

fn delete_fitted(d: &mut Document, range: Range) -> Result<Range, ModelError> {
    let fitted = d.fit_inline_deletion(range)?;
    d.delete(fitted).unwrap();
    Ok(fitted)
}

#[test]
fn a_deletion_that_empties_a_node_takes_the_node_as_delete_range_does() {
    let cases = [
        ((10, 11), "ab[gs[m◆x]m]gcd", (9, 12)),
        ((9, 12), "ab[gs[m◆x]m]gcd", (9, 12)),
        ((6, 8), "ab[gs[m◆]m]gcd", (5, 9)),
        ((4, 5), "ab[g[m◆x]m[m◆]m]gcd", (4, 5)),
        ((4, 12), "abcd", (3, 13)),
    ];
    for ((from, to), expected, (start, end)) in cases {
        let mut d = doc_b();
        let taken = delete_fitted(&mut d, Range::new(from, to)).unwrap();
        assert_eq!(show(&d), expected, "{from}..{to}");
        assert_eq!(taken, Range::new(start, end), "{from}..{to}");
        check_inline(&d);
        d.undo().unwrap();
        assert_eq!(show(&d), DOC_B, "undone");
    }
}

#[test]
fn a_deletion_of_part_of_a_nodes_content_it_cannot_do_without_is_refused() {
    let mut d = doc_b();
    assert!(matches!(
        d.fit_inline_deletion(6..7),
        Err(ModelError::InlineContent { family, id: Some(_) }) if family == "member"
    ));
    assert!(matches!(
        d.delete(6..7),
        Err(ModelError::InlineContent { .. })
    ));
    assert!(d.fit_inline_deletion(5..9).is_ok(), "one member of two");
    let mut one = doc_b();
    delete_fitted(&mut one, Range::new(9, 12)).unwrap();
    assert_eq!(show(&one), "ab[gs[m◆x]m]gcd");
    assert!(matches!(
        one.fit_inline_deletion(5..9),
        Err(ModelError::InlineContent { .. })
    ));
    assert_eq!(show(&d), DOC_B);
}

#[test]
fn a_type_kept_when_empty_refuses_the_deletion_instead() {
    let d = doc_b_with(schema_keeping_members());
    assert!(matches!(
        d.fit_inline_deletion(10..11),
        Err(ModelError::InlineContent { family, .. }) if family == "member"
    ));
    assert_eq!(d.fit_inline_deletion(4..12).unwrap(), Range::new(3, 13));
    assert_eq!(show(&d), DOC_B);
}

#[test]
fn a_node_that_may_be_empty_stays_empty() {
    let mut d = testing::fresh_with_schema(schema());
    d.insert(1, "abcd").unwrap();
    d.insert_inline_with(3, "ig", &BTreeMap::new(), &InlineFragment::new().text("xy"))
        .unwrap();
    assert_eq!(d.fit_inline_deletion(4..6).unwrap(), Range::new(4, 6));
    d.delete(4..6).unwrap();
    assert_eq!(show(&d), "ab[i]icd");
}

#[test]
fn content_a_merge_left_refused_is_read_and_reported() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut base = doc_b();
    let mut a = base.fork().unwrap();
    let mut b = base.fork().unwrap();
    a.delete(a.fit_inline_deletion(5..9).unwrap()).unwrap();
    b.delete(b.fit_inline_deletion(9..12).unwrap()).unwrap();
    sync(&mut a, &mut b);
    assert_eq!(show(&a), "ab[gs]gcd");
    let group = a.inline_nodes().into_iter().next().unwrap();
    assert!(!a.inline_content_valid(&group));
    let content = |d: &Document| -> Vec<_> {
        d.inline_problems()
            .into_iter()
            .filter(|p| p.fault == InlineFault::Content)
            .collect()
    };
    let problems = content(&a);
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].id, group.id);
    assert_eq!((problems[0].open, problems[0].close), (Some(3), Some(5)));
    assert_eq!(a.inline_problems().len(), 3, "and two dangling members");
    assert_eq!(a.inline_problems_uncached().unwrap(), a.inline_problems());
    a.insert(4, "t").unwrap();
    a.insert_inline_with(
        6,
        "member",
        &BTreeMap::new(),
        &InlineFragment::new().atom("image", Payload::new()),
    )
    .unwrap();
    assert_eq!(show(&a), "ab[gts[m◆]m]gcd");
    assert!(content(&a).is_empty());
}

#[test]
fn a_schema_without_expressions_checks_nothing() {
    let mut d = inline_common::doc_with("abcd");
    let group = d.insert_inline(3, "group", &BTreeMap::new()).unwrap();
    d.insert(4, "\n").unwrap();
    d.delete(4..5).unwrap();
    assert!(d.inline_problems().is_empty());
    assert!(d.inline_content_allows(4, "anything"));
    assert_eq!(d.fit_inline_deletion(4..4).unwrap(), Range::new(4, 4));
    assert!(d.inline(&group).is_some());
}
