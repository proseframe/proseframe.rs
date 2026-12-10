//! Port of `prosemirror-search/test/test-search.ts` at 647a36f, whole,
//! in the original's order, then the cases the port adds (the engine's
//! own rules: case folding, whole words, atoms and containers, one undo
//! step, hidden text left to the caller, a long document).
//!
//! prosemirror-search, MIT, Copyright (C) 2024 by Marijn Haverbeke
//! <marijn@haverbeke.berlin> and others. See `src/engine/NOTICE`.
use std::rc::Rc;

use proseframe::document::search::feature as search_feature;
use proseframe::engine::search::{
    self, Pattern, PatternMatch, ReplaceStep, SearchMatch, SearchQuery,
};
use proseframe::engine::{Command, Editor, Outcome, Selection};
use proseframe::model::{Document, Mark, Range, builtin};

use crate::harness::apply::{editor_for, run_on};
use crate::harness::builder::Built;

struct Re(regex::Regex);

impl Pattern for Re {
    fn find_at(&self, haystack: &str, start: usize) -> Option<PatternMatch> {
        let caps = self.0.captures_at(haystack, start)?;
        let whole = caps.get(0)?;
        Some(PatternMatch {
            range: whole.range(),
            groups: caps.iter().skip(1).map(|g| g.map(|g| g.range())).collect(),
        })
    }
}

fn re(source: &str) -> Option<Rc<dyn Pattern>> {
    regex::Regex::new(source)
        .ok()
        .map(|r| Rc::new(Re(r)) as Rc<dyn Pattern>)
}

struct Q {
    query: SearchQuery,
    range: Option<Range>,
}

fn q(search: &str) -> Q {
    Q {
        query: SearchQuery::new(search),
        range: None,
    }
}

impl Q {
    fn replace(mut self, r: &str) -> Q {
        self.query = self.query.replace(r);
        self
    }
    fn regexp(mut self) -> Q {
        let source = self.query.search().to_owned();
        self.query = self.query.regexp(re(&source));
        self
    }
    fn range(mut self, from: usize, to: usize) -> Q {
        self.range = Some(Range::new(from, to));
        self
    }
}

fn editor(start: &Built) -> Editor {
    let mut ed = editor_for(start);
    ed.add_feature(search_feature()).unwrap();
    ed
}

fn test_sel(
    q: Q,
    start: Built,
    find: impl Fn(&Document, &SearchQuery, Option<Range>, Range) -> Option<SearchMatch>,
) {
    let ed = editor(&start);
    let sel = ed.selection().range();
    let found = find(ed.document(), &q.query, q.range, sel);
    if start.has_tag("c") {
        let want = Range::new(start.tag("c"), start.tag("d"));
        assert_eq!(found.map(|m| m.range), Some(want));
    } else {
        assert_eq!(found, None);
    }
}

fn find_next(
    wrap: bool,
) -> impl Fn(&Document, &SearchQuery, Option<Range>, Range) -> Option<SearchMatch> {
    move |doc, query, scope, sel| search::next_match(doc, query, scope, wrap, sel.start, sel.end)
}

fn find_prev(
    wrap: bool,
) -> impl Fn(&Document, &SearchQuery, Option<Range>, Range) -> Option<SearchMatch> {
    move |doc, query, scope, sel| search::prev_match(doc, query, scope, wrap, sel.start, sel.end)
}

fn test_replace(q: Q, start: Built, next: Option<Built>, wrap: bool, forward: bool) {
    let mut ed = editor(&start);
    let sel = ed.selection().range();
    let step = search::replace_next_command(ed.document(), &q.query, q.range, sel, wrap, forward);
    let Some(next) = next else {
        assert_eq!(step, None, "the command should not apply");
        return;
    };
    match step.expect("the command applies") {
        ReplaceStep::Select(m) => {
            ed.set_selection(search::select(&m)).unwrap();
            assert_eq!(ed.document().spans(), next.document().spans());
            assert_eq!(ed.selection(), next.selection());
        }
        ReplaceStep::Replace { command, .. } => {
            let ran = run_on(ed, command.into()).unwrap_or_else(|f| panic!("{}", f.report));
            ran.expect(&start, Some(&next))
                .unwrap_or_else(|f| panic!("{}", f.report));
        }
    }
}

fn replace_next(q: Q, start: Built, next: Built) {
    test_replace(q, start, Some(next), true, true);
}

fn test_replace_all(q: Q, start: Built, next: Built) {
    let ed = editor(&start);
    let (command, _) = search::replace_all_command(ed.document(), &q.query, q.range, |_| false)
        .expect("something to replace");
    let ran = run_on(ed, command.into()).unwrap_or_else(|f| panic!("{}", f.report));
    ran.expect(&start, Some(&next))
        .unwrap_or_else(|f| panic!("{}", f.report));
}

mod find_next {
    use super::*;

    #[test]
    fn can_find_the_next_match() {
        test_sel(q("two"), doc!(p!("one <c>two<d> two")), find_next(true));
    }

    #[test]
    fn can_find_the_next_match_from_selection() {
        test_sel(
            q("two"),
            doc!(p!("one <a>two<b> <c>two<d>")),
            find_next(true),
        );
    }

    #[test]
    fn wraps_around_at_end_of_document() {
        test_sel(
            q("two"),
            doc!(p!("one <c>two<d> <a>two<b>")),
            find_next(true),
        );
    }

    #[test]
    fn doesnt_wrap_around_in_no_wrap_mode() {
        test_sel(q("two"), doc!(p!("one two <a>two<b>")), find_next(false));
    }

    #[test]
    fn can_search_a_limited_range() {
        test_sel(
            q("two").range(8, 12),
            doc!(p!("one two <a>two<b>")),
            find_next(true),
        );
    }

    #[test]
    fn wraps_within_the_given_range() {
        test_sel(
            q("two").range(4, 12),
            doc!(p!("two <c>two<d> <a>two<b>")),
            find_next(true),
        );
    }

    #[test]
    fn can_match_in_nested_structure() {
        test_sel(
            q("one"),
            doc!(
                blockquote!(p!("para <a>one<b>"), p!("para two")),
                p!("and <c>one<d>")
            ),
            find_next(true),
        );
    }
}

mod find_prev {
    use super::*;

    #[test]
    fn can_find_the_previous_match() {
        test_sel(
            q("two"),
            doc!(p!("one <c>two<d> <a>two<b>")),
            find_prev(true),
        );
    }

    #[test]
    fn wraps_around_at_start_of_document() {
        test_sel(
            q("two"),
            doc!(p!("one <a>two<b> <c>two<d>")),
            find_prev(true),
        );
    }

    #[test]
    fn doesnt_wrap_around_in_no_wrap_mode() {
        test_sel(q("two"), doc!(p!("one <a>two<b> two")), find_prev(false));
    }

    #[test]
    fn can_search_a_limited_range() {
        test_sel(
            q("two").range(8, 12),
            doc!(p!("one two <a>two<b>")),
            find_prev(true),
        );
    }

    #[test]
    fn wraps_within_the_given_range() {
        test_sel(
            q("two").range(4, 12),
            doc!(p!("two <a>two<b> <c>two<d>")),
            find_prev(true),
        );
    }

    #[test]
    fn can_match_in_nested_structure() {
        test_sel(
            q("one"),
            doc!(
                blockquote!(p!("para <c>one<d>"), p!("para two")),
                p!("and <a>one<b>")
            ),
            find_prev(true),
        );
    }
}

mod replace_next {
    use super::*;

    #[test]
    fn moves_to_a_match_when_not_already_on_one() {
        replace_next(
            q("one").replace("two"),
            doc!(p!("one one")),
            doc!(p!("<a>one<b> one")),
        );
    }

    #[test]
    fn can_replace_the_current_match() {
        replace_next(
            q("one").replace("two"),
            doc!(p!("<a>one<b> two")),
            doc!(p!("<a>two<b> two")),
        );
    }

    #[test]
    fn moves_selection_to_the_next_match() {
        replace_next(
            q("one").replace("two"),
            doc!(p!("<a>one<b> one")),
            doc!(p!("two <a>one<b>")),
        );
    }

    #[test]
    fn wraps_around_the_end_of_the_document() {
        replace_next(
            q("one").replace("two"),
            doc!(p!("one <a>one<b>")),
            doc!(p!("<a>one<b> two")),
        );
    }

    #[test]
    fn doesnt_wrap_with_wrapping_disabled() {
        test_replace(
            q("one").replace("two"),
            doc!(p!("one <a>one<b>")),
            Some(doc!(p!("one <a>two<b>"))),
            false,
            true,
        );
    }

    #[test]
    fn can_replace_within_a_limited_range() {
        replace_next(
            q("one").replace("two").range(1, 8),
            doc!(p!("one <a>one<b> one")),
            doc!(p!("<a>one<b> two one")),
        );
    }

    #[test]
    fn can_reuse_parts_of_the_match() {
        replace_next(
            q(r"\((.*?)\)").regexp().replace("[$1]"),
            doc!(p!("<a>(hi)<b> (x)")),
            doc!(p!("[hi] <a>(x)<b>")),
        );
    }

    #[test]
    fn can_reuse_matched_leaf_nodes() {
        replace_next(
            q(r"\((.*?)\)").regexp().replace("[$1]"),
            doc!(p!("<a>(", img!(), ")<b> (x)")),
            doc!(p!("[", img!(), "] <a>(x)<b>")),
        );
    }

    #[test]
    fn can_replace_in_nested_structure() {
        replace_next(
            q("one").replace("two"),
            doc!(
                blockquote!(p!("para <a>one<b>"), p!("para two")),
                p!("and one")
            ),
            doc!(
                blockquote!(p!("para two"), p!("para two")),
                p!("and <a>one<b>")
            ),
        );
    }

    #[test]
    fn doesnt_replace_reused_content() {
        let start = doc!(p!("<a>deux<b> trois"));
        let ed = editor(&start);
        let query = SearchQuery::new(".(eu).")
            .regexp(re(".(eu)."))
            .replace("p$1t");
        let m = search::find_next(ed.document(), &query, 0, ed.document().len()).unwrap();
        let edits = search::replacements(ed.document(), &query, &m);
        assert_eq!(
            edits,
            vec![
                search::Replacement {
                    range: Range::new(1, 2),
                    text: "p".into()
                },
                search::Replacement {
                    range: Range::new(4, 5),
                    text: "t".into()
                },
            ]
        );
        replace_next(
            SearchQuery::new(".(eu).")
                .regexp(re(".(eu)."))
                .replace("p$1t")
                .into_q(),
            start,
            doc!(p!("peut trois")),
        );
    }

    #[test]
    fn can_handle_multiple_references_to_groups() {
        replace_next(
            q("(ab)-(cd)").regexp().replace("$2$1$2"),
            doc!(p!("<a>ab-cd<b>")),
            doc!(p!("<a>cdabcd<b>")),
        );
    }

    #[test]
    fn replaces_non_matched_groups_with_nothing() {
        replace_next(
            q("(ab)|(cd)").regexp().replace("x$2"),
            doc!(p!("<a>ab<b>")),
            doc!(p!("<a>x<b>")),
        );
    }

    #[test]
    fn supports_matches_in_string_replacements() {
        replace_next(
            q("one").replace("$&$&"),
            doc!(p!("<a>one<b>")),
            doc!(p!("<a>oneone<b>")),
        );
    }
}

trait IntoQ {
    fn into_q(self) -> Q;
}

impl IntoQ for SearchQuery {
    fn into_q(self) -> Q {
        Q {
            query: self,
            range: None,
        }
    }
}

mod replace_current {
    use super::*;

    fn replace_current(q: Q, start: Built, next: Option<Built>) {
        test_replace(q, start, next, false, false);
    }

    #[test]
    fn does_nothing_when_not_at_a_match() {
        replace_current(q("one").replace("two"), doc!(p!("one")), None);
    }

    #[test]
    fn selects_the_replacement() {
        replace_current(
            q("one").replace("two"),
            doc!(p!("<a>one<b>")),
            Some(doc!(p!("<a>two<b>"))),
        );
    }

    #[test]
    fn replaces_delimiters_with_regexp() {
        replace_current(
            q("“([^”]+)”").regexp().replace("$1"),
            doc!(p!("This is the <a>“footnote”<b> text")),
            Some(doc!(p!("This is the <a>footnote<b> text"))),
        );
    }
}

mod replace_all {
    use super::*;

    #[test]
    fn replaces_all_instances() {
        test_replace_all(
            q("one").replace("two"),
            doc!(
                p!("this one"),
                p!("that one"),
                blockquote!(p!("another one"))
            ),
            doc!(
                p!("this two"),
                p!("that two"),
                blockquote!(p!("another two"))
            ),
        );
    }

    #[test]
    fn support_using_parts_of_the_match() {
        test_replace_all(
            q(r"(\d+)-(\d+)").regexp().replace("$1:$2"),
            doc!(p!("50-20 vs 40-15")),
            doc!(p!("50:20 vs 40:15")),
        );
    }

    #[test]
    fn works_within_a_limited_range() {
        test_replace_all(
            q("one").replace("two").range(3, 18),
            doc!(p!("one one one one one")),
            doc!(p!("one two two two one")),
        );
    }
}

mod filter {
    use super::*;

    #[test]
    fn lets_you_replace_only_emphasized_texts() {
        let filter: search::MatchFilter = Rc::new(|doc: &Document, m: &SearchMatch| {
            (m.range.start..m.range.end)
                .all(|p| doc.marks_at(p).contains(&Mark::flag(builtin::ITALIC)))
        });
        test_replace_all(
            Q {
                query: SearchQuery::new("one").replace("two").filter(filter),
                range: None,
            },
            doc!(
                p!("this one"),
                p!("that ", em!("one")),
                blockquote!(p!("another ", em!("one")))
            ),
            doc!(
                p!("this one"),
                p!("that ", em!("two")),
                blockquote!(p!("another ", em!("two")))
            ),
        );
    }
}

mod added {
    use super::*;

    fn all(start: &Built, query: &SearchQuery) -> Vec<Range> {
        let ed = editor(start);
        search::find_all(ed.document(), query, None)
            .into_iter()
            .map(|m| m.range)
            .collect()
    }

    #[test]
    fn case_is_folded_unless_asked() {
        let start = doc!(p!("Afternoon afternoon AFTERNOON"));
        assert_eq!(all(&start, &SearchQuery::new("afternoon")).len(), 3);
        assert_eq!(
            all(&start, &SearchQuery::new("afternoon").case_sensitive(true)),
            vec![Range::new(11, 20)]
        );
    }

    #[test]
    fn whole_words_skip_matches_inside_words() {
        let start = doc!(p!("care careful carer care."));
        assert_eq!(all(&start, &SearchQuery::new("care")).len(), 4);
        assert_eq!(
            all(&start, &SearchQuery::new("care").whole_word(true)),
            vec![Range::new(1, 5), Range::new(20, 24)]
        );
        let years = doc!(p!("2019 and 19"));
        assert_eq!(
            all(&years, &SearchQuery::new("19").whole_word(true)),
            vec![Range::new(10, 12)]
        );
    }

    #[test]
    fn never_matches_across_blocks_or_atoms() {
        let start = doc!(p!("one"), p!("two"), p!("on", img!(), "e"));
        assert_eq!(
            all(&start, &SearchQuery::new("onetwo")),
            Vec::<Range>::new()
        );
        assert_eq!(
            all(&start, &SearchQuery::new("one")),
            vec![Range::new(1, 4)]
        );
    }

    #[test]
    fn matches_inside_formatting() {
        let start = doc!(p!("a ", strong!("bo"), "ld word"));
        assert_eq!(
            all(&start, &SearchQuery::new("bold")),
            vec![Range::new(3, 7)]
        );
    }

    #[test]
    fn an_invalid_regular_expression_matches_nothing() {
        let start = doc!(p!("(one)"));
        let query = SearchQuery::new("(one").regexp(re("(one"));
        assert!(!query.is_valid());
        assert_eq!(all(&start, &query), Vec::<Range>::new());
        assert_eq!(all(&start, &SearchQuery::new("")), Vec::<Range>::new());
    }

    #[test]
    fn an_empty_regular_expression_match_matches_nothing() {
        let start = doc!(p!("abc"));
        let query = SearchQuery::new("x*").regexp(re("x*"));
        assert_eq!(all(&start, &query), Vec::<Range>::new());
    }

    #[test]
    fn regular_expressions_count_characters_not_bytes() {
        let start = doc!(p!("café — naïve café"));
        let query = SearchQuery::new("caf.").regexp(re("caf."));
        assert_eq!(
            all(&start, &query),
            vec![Range::new(1, 5), Range::new(14, 18)]
        );
    }

    #[test]
    fn escapes_name_characters_unless_literal() {
        let start = doc!(p!("a\tb"));
        assert_eq!(all(&start, &SearchQuery::new(r"a\tb")).len(), 1);
        assert_eq!(
            all(&start, &SearchQuery::new(r"a\tb").literal(true)).len(),
            0
        );
    }

    #[test]
    fn replace_all_is_one_undo_step() {
        let start = doc!(p!("one two one"), p!("one"));
        let mut ed = editor(&start);
        let query = SearchQuery::new("one").replace("three");
        let (command, count) =
            search::replace_all_command(ed.document(), &query, None, |_| false).unwrap();
        assert_eq!(count, 3);
        assert!(matches!(ed.execute(command), Ok(Outcome::Applied(_))));
        assert_eq!(ed.document().block_text(0).unwrap(), "three two three");
        assert_eq!(ed.document().block_text(1).unwrap(), "three");
        ed.execute(Command::Undo).unwrap();
        assert_eq!(ed.document().block_text(0).unwrap(), "one two one");
        assert_eq!(ed.document().block_text(1).unwrap(), "one");
        ed.execute(Command::Redo).unwrap();
        assert_eq!(ed.document().block_text(0).unwrap(), "three two three");
    }

    #[test]
    fn replace_all_skips_what_the_caller_skips() {
        let start = doc!(p!("one"), blockquote!(p!("one")), p!("one"));
        let mut ed = editor(&start);
        let query = SearchQuery::new("one").replace("two");
        let quoted = ed.document().block(1).unwrap().range;
        let (command, count) = search::replace_all_command(ed.document(), &query, None, |m| {
            quoted.start <= m.range.start && m.range.end <= quoted.end
        })
        .unwrap();
        assert_eq!(count, 2);
        ed.execute(command).unwrap();
        let texts: Vec<String> = (0..3)
            .map(|i| ed.document().block_text(i).unwrap())
            .collect();
        assert_eq!(texts, ["two", "one", "two"]);
    }

    #[test]
    fn replacing_with_nothing_deletes() {
        let start = doc!(p!("um, so um, yes"));
        let mut ed = editor(&start);
        let query = SearchQuery::new("um, ").replace("");
        let (command, count) =
            search::replace_all_command(ed.document(), &query, None, |_| false).unwrap();
        assert_eq!(count, 2);
        ed.execute(command).unwrap();
        assert_eq!(ed.document().block_text(0).unwrap(), "so yes");
    }

    #[test]
    fn replacement_takes_the_formatting_it_replaces() {
        let start = doc!(p!("a ", strong!("one"), " b"));
        let ed = editor(&start);
        let query = SearchQuery::new("one").replace("two");
        let (command, _) =
            search::replace_all_command(ed.document(), &query, None, |_| false).unwrap();
        let ran = run_on(ed, command.into()).unwrap_or_else(|f| panic!("{}", f.report));
        ran.expect(&start, Some(&doc!(p!("a ", strong!("two"), " b"))))
            .unwrap_or_else(|f| panic!("{}", f.report));
    }

    #[test]
    fn replacement_text_runs_no_input_rule() {
        let start = doc!(p!("x y"));
        let mut ed = editor(&start);
        let query = SearchQuery::new("x").replace("\"");
        let (command, _) =
            search::replace_all_command(ed.document(), &query, None, |_| false).unwrap();
        ed.execute(command).unwrap();
        assert_eq!(ed.document().block_text(0).unwrap(), "\" y");
    }

    #[test]
    fn replace_next_selects_the_next_match_after_a_longer_replacement() {
        let start = doc!(p!("<a>ab<b> ab ab"));
        let mut ed = editor(&start);
        let query = SearchQuery::new("ab").replace("abcd");
        let sel = ed.selection().range();
        let Some(ReplaceStep::Replace { command, .. }) =
            search::replace_next_command(ed.document(), &query, None, sel, true, true)
        else {
            panic!("a replacement")
        };
        ed.execute(command).unwrap();
        assert_eq!(ed.document().block_text(0).unwrap(), "abcd ab ab");
        assert_eq!(ed.selection(), Selection::new(6, 8));
    }

    #[test]
    fn matches_in_a_table_cell_and_a_code_block() {
        let start = doc!(
            table!(tr!(td!(p!("the cell")), td!(p!("other")))),
            pre!("let cell = 1;")
        );
        assert_eq!(all(&start, &SearchQuery::new("cell")).len(), 2);
    }

    #[test]
    fn a_thousand_matches_in_a_long_document() {
        let paragraphs: Vec<_> = (0..400)
            .map(|i| format!("Paragraph {i}: the participant said the rent was late, the landlord said the rent was due."))
            .collect();
        let mut doc = Document::in_memory();
        for (i, text) in paragraphs.iter().enumerate() {
            if i > 0 {
                doc.split_block(doc.len(), proseframe::model::BlockType::Paragraph)
                    .unwrap();
            }
            let at = doc.len();
            doc.insert(at, text).unwrap();
        }
        let query = SearchQuery::new("the");
        let started = std::time::Instant::now();
        let found = search::find_all(&doc, &query, None);
        let took = started.elapsed();
        assert_eq!(found.len(), 1600);
        eprintln!(
            "find_all: {} matches over {} blocks in {took:?}",
            found.len(),
            doc.block_count()
        );
        assert!(took < std::time::Duration::from_millis(1500), "{took:?}");
    }
}

mod containers {
    use super::*;
    use proseframe::model::{InlineFragment, InlineSpec};

    #[test]
    fn replaces_inside_an_inline_container() {
        let mut schema = proseframe::model::Schema::builtin();
        schema
            .add_inline(InlineSpec::container("footnote"))
            .unwrap();
        let mut doc = Document::in_memory_with_schema(schema);
        doc.insert(1, "text").unwrap();
        doc.insert_inline_with(
            5,
            "footnote",
            &Default::default(),
            &InlineFragment::new().text("This is the footnote text"),
        )
        .unwrap();
        let config = {
            let mut c =
                proseframe::engine::SurfaceConfig::rich_text_for(proseframe::engine::Platform::Mac);
            c.allowed_blocks = proseframe::engine::SurfaceConfig::every_block_of(doc.schema());
            c
        };
        let mut ed = Editor::with_document(doc, config);
        ed.add_feature(search_feature()).unwrap();
        let query = SearchQuery::new("footnote").replace("NOTE");
        let m = search::find_all(ed.document(), &query, None);
        assert_eq!(m.len(), 1);
        ed.set_selection(search::select(&m[0])).unwrap();
        let sel = ed.selection().range();
        let Some(ReplaceStep::Replace { command, .. }) =
            search::replace_next_command(ed.document(), &query, None, sel, false, false)
        else {
            panic!("a replacement")
        };
        ed.execute(command).unwrap();
        let text = ed.document().block_text(0).unwrap();
        assert!(text.contains("This is the NOTE text"), "{text:?}");
        assert_eq!(
            text.chars().filter(|&c| c == '\u{fffc}').count(),
            2,
            "{text:?}"
        );
    }
}
