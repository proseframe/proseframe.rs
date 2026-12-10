use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use proseframe::adapter::front_end::{Bound, FrontEnd, Mount};
use proseframe::document::testing::Chosen;
use proseframe::document::{
    Edit, EditOptions, Effect, Error, Feature, Here, Initial, Kit, Look, Notice, Plugin, PluginKey,
    Subscription, Writes, comments,
};
use proseframe::engine::block_cache::FollowedBlock;
use proseframe::engine::drawn::{DrawByBlock, DrawnBlocks, DrawnRun, DrawnText};
use proseframe::engine::hidden::{HiddenKind, HiddenRange, HiddenText, HideMarks};
use proseframe::engine::input_rules::InputRule;
use proseframe::engine::search::{SearchQuery, find_all_as_read, find_all_as_read_where};
use proseframe::engine::{
    Command, CommandArgs, CommandSpec, CommandStep, Keystroke, Outcome, Selection,
};
use proseframe::extension::layout::DocumentLayout;
use proseframe::extension::{BlockParts, Extension, Part, PartsBlock};
use proseframe::model::testing::{skip_unless_merge, skip_unless_persist};
use proseframe::model::{Annotation, Contents, Mark, MarkSpec, Range};
use proseframe::view::MonoShaper;
use proseframe::view::test_host::TestHost;
use proseframe::{Block, Document, Session};

use super::{block_on, paragraphs_of, session, texts, type_text, undo};

const A: u64 = 65;
const B: u64 = 66;
const KEY: &str = "mod-shift-h";
const NAMES: [&str; 3] = ["highlight", "stamp", "notes"];

struct Painter;
impl Extension for Painter {}

#[derive(Default)]
struct Tally(usize);
impl Plugin for Tally {
    fn after_edit(&mut self, _edit: &mut Edit<'_>) -> Result<(), Error> {
        self.0 += 1;
        Ok(())
    }
}
const TALLY: PluginKey<Tally> = PluginKey::new("tally");

struct Echo;
impl DrawnText for Echo {
    fn runs(&self, _doc: &Contents) -> Vec<DrawnRun> {
        vec![DrawnRun::new(1, "echo")]
    }
}

fn highlight() -> Feature {
    Feature::new("highlight")
        .mark(MarkSpec::flag("highlight"), Look::plain().bold())
        .key(KEY, Command::ToggleFormat(Mark::flag("highlight")))
        .input_rule(InputRule::mark("highlight", "==", Mark::flag("highlight")))
}

fn stamp() -> Feature {
    let spec = |name: &str| CommandSpec::new(name).effect(Effect::Writes(Writes::Text));
    Feature::new("stamp")
        .command(spec("stamp"), |edit, args| {
            let end = edit.read().end();
            edit.insert(&end, args.str("text").unwrap_or("!"))?;
            Ok(CommandStep::done())
        })
        .command(spec("smudge"), |edit, _| {
            let end = edit.read().end();
            edit.insert(&end, "smudge")?;
            Err(Error::Busy)
        })
}

fn notes() -> Feature {
    Feature::new("notes")
        .annotation("note", Look::painted())
        .mark(MarkSpec::flag("aside"), Look::plain())
        .hide(HideMarks::named(HiddenKind::Omitted, ["aside"]))
        .drawn(Echo)
        .plugin(&TALLY, Tally::default)
        .extension(|| Painter)
}

fn kit() -> Kit {
    [highlight(), stamp(), notes()]
        .into_iter()
        .fold(Kit::rich_text(), |kit, feature| kit.with(feature).unwrap())
}

fn document(kit: &Kit, paragraphs: &[&str]) -> Document<Chosen> {
    let initial = Initial::new().content(paragraphs_of(paragraphs));
    Document::create(Chosen, kit.profile("notes"), session().0, initial).unwrap()
}

fn press(doc: &Document<Chosen>, key: &str) -> bool {
    let platform = doc.profile().config().keymap.platform();
    let key = Keystroke::parse_for(key, platform).unwrap();
    doc.press(&key).unwrap().is_applied()
}

fn custom(doc: &Document<Chosen>, name: &str) -> Result<Outcome, Error> {
    doc.execute(Command::Custom {
        name: name.into(),
        args: CommandArgs::new().with("text", "?"),
    })
}

fn annotate(doc: &Document<Chosen>, kind: &str) -> bool {
    let annotate = Command::Annotate {
        range: Some(Range::new(1, 4)),
        annotation: Annotation::of_kind(kind),
    };
    doc.execute(annotate).unwrap().is_applied()
}

fn highlights(doc: &Document<Chosen>) -> bool {
    doc.read(|r| r.active_marks().contains(&Mark::flag("highlight")))
        .unwrap()
}

fn type_each(doc: &Document<Chosen>, text: &str) {
    for letter in text.chars() {
        type_text(doc, &letter.to_string());
    }
}

fn rewrite(doc: &Document<Chosen>, rewrite: Rewrite) {
    doc.edit(EditOptions::undoable("rewrite"), rewrite).unwrap();
}

fn plugin_notices(doc: &Document<Chosen>) -> (Subscription, Rc<RefCell<Vec<bool>>>) {
    let told = Rc::new(RefCell::new(Vec::new()));
    let seen = told.clone();
    let watching = doc.observe(move |notice| {
        let plugin = matches!(notice, Notice::Plugin { .. });
        seen.borrow_mut().push(plugin);
    });
    (watching, told)
}

fn tally(doc: &Document<Chosen>) -> Option<usize> {
    doc.plugin(&TALLY, |tally| tally.0).unwrap()
}

fn other() -> Feature {
    Feature::new("other").key("mod-j", bold())
}

fn bold() -> Command {
    Command::ToggleFormat(Mark::flag("bold"))
}

type Rewrite = fn(&mut Edit<'_>) -> Result<(), Error>;
type Refused = (Feature, &'static str);

fn strike_rule() -> InputRule {
    InputRule::replace("strike", "->", "to")
}

#[test]
fn a_kits_features_are_on_each_of_its_documents_with_a_plugin_of_its_own() {
    let kit = kit();
    assert_eq!(kit.features(), NAMES);
    assert_eq!(kit.profile("notes").features(), NAMES);
    assert!(kit.schema().mark("highlight").is_some());
    let (busy, quiet) = (document(&kit, &[""]), document(&kit, &[""]));
    assert_eq!(busy.features().unwrap(), NAMES);
    type_each(&busy, "ab");
    assert_eq!((tally(&busy), tally(&quiet)), (Some(2), Some(0)));

    let comments = comments::feature("comment").look("query", Look::plain().italic());
    let doc = document(&Kit::rich_text().with(comments).unwrap(), &["a remark"]);
    assert_eq!(doc.features().unwrap(), ["comments"]);
    let allowed = ["comment", "query", "note"].map(|kind| annotate(&doc, kind));
    assert_eq!(allowed, [true, true, false]);
}

#[test]
fn a_kit_refuses_a_feature_that_clashes_or_cannot_be_drawn() {
    let stamp = CommandSpec::new("stamp").effect(Effect::Writes(Writes::Text));
    let command = other().command(stamp, |_, _| Ok(CommandStep::done()));
    let (flag, plain, painted) = (MarkSpec::flag, Look::plain, Look::painted());
    let highlight = flag("highlight");
    let cases: Vec<Refused> = vec![
        (Feature::new("stamp"), "stamp is taken"),
        (other().mark(highlight, plain()), "highlight is taken"),
        (other().mark(flag("bold"), plain()), "bold is taken"),
        (other().key(KEY, bold()), "mod-shift-h is taken"),
        (other().key("mod-j", bold()), "mod-j is taken"),
        (command, "stamp is taken"),
        (other().plugin(&TALLY, Tally::default), "tally is taken"),
        (other().input_rule(strike_rule()), "strike is taken"),
        (other().annotation("flag", painted), "flag is painted"),
        (other().key("mod-", bold()), "mod- is not a keystroke"),
    ];
    for (feature, expected) in cases {
        let error = kit().with(feature).expect_err(expected).to_string();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn a_document_refuses_a_feature_it_cannot_take_and_puts_none_of_it_on() {
    let second = PluginKey::<Tally>::new("second");
    let half_on = other().plugin(&second, Tally::default);
    let (flag, plain) = (MarkSpec::flag, Look::plain);
    let cases: Vec<Refused> = vec![
        (Feature::new("stamp"), "stamp is taken"),
        (other().mark(flag("glow"), plain()), "schema lacks glow"),
        (other().key(KEY, bold()), "mod-shift-h is taken"),
        (other().annotation("note", plain()), "note is taken"),
        (half_on.input_rule(strike_rule()), "strike is taken"),
    ];
    for (feature, expected) in cases {
        let doc = document(&kit(), &["text"]);
        let error = doc.add_feature(feature).expect_err(expected).to_string();
        assert!(error.contains(expected), "{error}");
        assert_eq!(doc.features().unwrap(), NAMES, "{expected}");
        assert!(!press(&doc, "mod-j"), "{expected}");
        let second = doc.plugin(&second, |tally| tally.0).unwrap();
        assert_eq!(second, None, "{expected}");
    }
}

#[test]
fn a_features_key_typing_rule_and_commands_work_and_a_failed_command_writes_nothing() {
    let doc = document(&kit(), &[""]);
    assert!(press(&doc, KEY));
    assert!(highlights(&doc));
    assert!(press(&doc, KEY));
    assert!(!highlights(&doc));

    type_each(&doc, "==loud==");
    assert_eq!(texts(&doc), ["loud"]);
    doc.execute(Command::SelectAll).unwrap();
    assert!(highlights(&doc));

    assert!(custom(&doc, "stamp").unwrap().is_applied());
    assert_eq!(texts(&doc), ["loud?"]);
    assert!(undo(&doc));
    assert!(custom(&doc, "smudge").is_err());
    assert_eq!(texts(&doc), ["loud"]);
}

#[test]
fn removing_a_feature_takes_all_of_it_off_and_the_documents_marks_still_open() {
    let kit = kit();
    let doc = document(&kit, &["marked text"]);
    doc.execute(Command::SelectAll).unwrap();
    assert!(press(&doc, KEY));
    assert!(annotate(&doc, "note"));
    rewrite(&doc, |edit| {
        let text = edit.read().find("text").unwrap();
        edit.format(&text, &Mark::flag("aside"), true)
    });
    let hidden = doc.read(|r| r.hidden().spans().to_vec()).unwrap();
    assert_eq!(hidden, [Range::new(8, 12)]);
    assert!(!doc.read(|r| r.drawn().is_empty()).unwrap());
    let (_watching, told) = plugin_notices(&doc);

    for name in NAMES {
        assert!(doc.remove_feature(name).unwrap(), "{name}");
        assert!(!doc.remove_feature(name).unwrap(), "{name} again");
    }
    assert!(doc.features().unwrap().is_empty());
    assert_eq!(*told.borrow(), [true; 3]);

    assert!(!press(&doc, KEY));
    assert!(!custom(&doc, "stamp").unwrap().is_applied());
    assert!(!annotate(&doc, "note"));
    assert_eq!(tally(&doc), None);
    let bare = doc.read(|r| r.hidden().is_empty() && r.drawn().is_empty());
    assert!(bare.unwrap());
    type_each(&doc, "==x==");
    assert!(texts(&doc)[0].contains("==x=="));

    if !skip_unless_persist() {
        return;
    }
    let saved = doc.checkpoint().unwrap();
    let opened = Document::open(Chosen, kit.profile("notes"), session().0, &saved).unwrap();
    opened.execute(Command::SelectAll).unwrap();
    assert!(highlights(&opened));
    assert_eq!(opened.read(|r| r.annotations().len()).unwrap(), 1);
}

#[test]
fn a_feature_added_later_works_and_every_observer_is_told() {
    let doc = document(&kit(), &["text"]);
    for name in ["highlight", "notes"] {
        doc.remove_feature(name).unwrap();
    }
    let (_watching, told) = plugin_notices(&doc);

    doc.add_feature(notes()).unwrap();
    doc.add_feature(highlight()).unwrap();
    assert_eq!(doc.features().unwrap(), ["stamp", "notes", "highlight"]);
    assert_eq!(*told.borrow(), [true; 2]);

    assert!(press(&doc, KEY));
    assert!(highlights(&doc));
    assert!(annotate(&doc, "note"));
    assert!(tally(&doc) > Some(0));
    assert!(!doc.read(|r| r.drawn().is_empty()).unwrap());
}

type View = (DocumentLayout, FrontEnd);
type HeaderCase = (&'static str, Rewrite, &'static [(usize, u64)]);

fn open(doc: &Document<Chosen>) -> View {
    Mount::new(doc).open(TestHost::typography()).unwrap()
}

fn bind<T>(doc: &Document<Chosen>, view: &mut View, f: impl FnOnce(&mut Bound<'_>) -> T) -> T {
    let (layout, core) = view;
    Mount::new(doc).bind(core, layout, f).unwrap()
}

fn picked(doc: &Document<Chosen>, view: &mut View) -> [bool; 3] {
    bind(doc, view, |bound| {
        let look = bound.layout.mark_look("highlight").is_some();
        let drawn = bound.layout.draws_annotations("note");
        [look, drawn, bound.core.extension::<Painter>().is_some()]
    })
}

#[test]
fn every_view_picks_up_a_features_parts_and_drops_them_when_it_goes() {
    let doc = document(&kit(), &["text"]);
    let mut view = open(&doc);
    assert_eq!(picked(&doc, &mut view), [true, true, true]);

    doc.remove_feature("notes").unwrap();
    assert_eq!(picked(&doc, &mut view), [true, false, false]);
    doc.remove_feature("highlight").unwrap();
    assert_eq!(picked(&doc, &mut view), [false, false, false]);

    doc.add_feature(notes()).unwrap();
    assert_eq!(picked(&doc, &mut view), [false, true, true]);
    assert_eq!(picked(&doc, &mut open(&doc)), [false, true, true]);
}

#[derive(Clone, Default)]
struct Turns(Rc<RefCell<BTreeSet<usize>>>);

fn speaker(document: &Contents, index: usize) -> Option<u8> {
    let text = document.block_text(index)?;
    text.split_once(':').map(|(name, _)| name.as_bytes()[0])
}

impl BlockParts for Turns {
    fn parts(&self, block: &PartsBlock<'_>) -> Vec<Part> {
        self.0.borrow_mut().insert(block.index);
        let above = (0..block.index).rev();
        let before = above
            .map(|i| speaker(block.document, i))
            .find(Option::is_some);
        match speaker(block.document, block.index) {
            Some(name) if Some(Some(name)) != before => {
                vec![Part::at(0, 16.0).with_key(name.into())]
            }
            _ => Vec::new(),
        }
    }

    fn reach(&self, block: &PartsBlock<'_>) -> std::ops::Range<usize> {
        block.index..block.document.block_count()
    }
}

fn headers(doc: &Document<Chosen>, view: &mut View) -> Vec<(usize, u64)> {
    let shaper = MonoShaper { advance: 10.0 };
    let headers = |bound: &mut Bound<'_>| {
        bound.layout.set_width(600.0);
        bound.layout.layout_all(bound.editor.document(), &shaper);
        let headers = bound.layout.headers_in(0.0..f32::MAX);
        headers.iter().map(|h| (h.block, h.key)).collect()
    };
    bind(doc, view, headers)
}

fn spoken(turns: Turns) -> Document<Chosen> {
    let turns = Feature::new("turns").block_parts("turns", turns);
    let kit = Kit::rich_text().with(turns).unwrap();
    let lines = ["A: one", "A: two", "B: three", "B: four", "A: five", "six"];
    document(&kit, &lines)
}

#[test]
fn headers_after_a_teammates_change_equal_a_fresh_views() {
    if !skip_unless_merge() {
        return;
    }
    let cases: [HeaderCase; 3] = [
        (
            "a speaker renamed",
            |edit| {
                let name = edit.read().find("B: three").unwrap();
                edit.replace(&name, "A: three").map(drop)
            },
            &[(0, A), (3, B), (4, A)],
        ),
        (
            "a paragraph removed",
            |edit| {
                let gone = edit.read().blocks().nth(4).unwrap().id().clone();
                edit.remove_block(&gone)
            },
            &[(0, A), (2, B)],
        ),
        (
            "a split whose new half has its own speaker",
            |edit| {
                let two = edit.read().find("two").unwrap();
                let at = edit.replace(&two, "B: two")?.start().clone();
                edit.split(&at, Block::new("paragraph")).map(drop)
            },
            &[(0, A), (2, B), (5, A)],
        ),
    ];
    for (label, change, expected) in cases {
        let doc = spoken(Turns::default());
        let mut view = open(&doc);
        headers(&doc, &mut view);
        let teammate = doc.fork(Session::new("p-18")).unwrap();
        rewrite(&teammate, change);
        block_on(doc.receive(&teammate.replica_packet().unwrap(), Here)).unwrap();

        let after = headers(&doc, &mut view);
        assert_eq!(after, expected, "{label}");
        let fresh = headers(&doc, &mut open(&doc));
        assert_eq!(after, fresh, "{label}: a fresh view");
    }
}

#[test]
fn a_key_typed_in_one_paragraph_asks_only_the_headers_that_read_it() {
    let turns = Turns::default();
    let doc = spoken(turns.clone());
    let mut view = open(&doc);
    headers(&doc, &mut view);
    turns.0.borrow_mut().clear();

    rewrite(&doc, |edit| {
        let at = edit.read().find("four").unwrap().end().clone();
        edit.insert(&at, "!").map(drop)
    });
    headers(&doc, &mut view);
    assert_eq!(*turns.0.borrow(), BTreeSet::from([3, 4, 5]));
}

#[test]
fn a_followed_paragraph_keeps_its_number_through_changes_around_it_and_to_it() {
    let cases: [(&str, Rewrite, usize); 5] = [
        (
            "a block added before it",
            |edit| {
                let at = edit.read().first_block().end();
                edit.split(&at, Block::new("paragraph")).map(drop)
            },
            4,
        ),
        (
            "typed in",
            |edit| {
                let at = edit.read().find("p3").unwrap().end().clone();
                edit.insert(&at, "x").map(drop)
            },
            4,
        ),
        (
            "a block before it joined",
            |edit| {
                let empty = edit.read().blocks().nth(1).unwrap().id().clone();
                edit.join(&empty).map(drop)
            },
            3,
        ),
        (
            "split, it is the first half",
            |edit| {
                let at = edit.read().find("3x").unwrap().start().clone();
                edit.split(&at, Block::new("paragraph")).map(drop)
            },
            3,
        ),
        (
            "joined to the one before, it is the joined block",
            |edit| {
                let own = edit.read().blocks().nth(3).unwrap().id().clone();
                edit.join(&own).map(drop)
            },
            2,
        ),
    ];
    let doc = document(&Kit::rich_text(), &["p0", "p1", "p2", "p3", "p4"]);
    let mut block = doc.read(|r| FollowedBlock::new(&r, 3)).unwrap();
    for (label, change, expected) in cases {
        rewrite(&doc, change);
        let at = doc.read(|r| block.follow(&r)).unwrap();
        assert_eq!(at, Some(expected), "{label}");
    }
    assert_eq!(texts(&doc), ["p0", "p1", "p2p", "3x", "p4"]);

    let other = document(&Kit::rich_text(), &["p0"]);
    let elsewhere = other.read(|r| block.follow(&r)).unwrap();
    assert_eq!(elsewhere, None, "another document's changes cannot be told");
    rewrite(&doc, cases[0].1);
    let at = doc.read(|r| block.follow(&r)).unwrap();
    assert_eq!(at, Some(3), "it follows on from before the other document");
}

const COUNT: &str = "count";
const PAGE_OF_PARAGRAPHS: usize = 200;

#[derive(Clone, Default)]
struct Counts(Rc<RefCell<BTreeSet<usize>>>);

impl DrawnBlocks for Counts {
    fn runs(&self, doc: &Contents, block: usize) -> Vec<DrawnRun> {
        self.0.borrow_mut().insert(block);
        let count = doc.object_get(&[COUNT, "count"]);
        let count = count.and_then(|value| value.as_int()).unwrap_or(0);
        let end = doc.block(block).map(|info| info.text_range().end);
        end.map(|end| DrawnRun::new(end, count.to_string()))
            .into_iter()
            .collect()
    }
}

type Reader = fn(&Document<Chosen>, &mut View) -> usize;

#[test]
fn right_after_a_side_object_write_every_paragraphs_new_answer_is_heard_and_found() {
    let shaper = MonoShaper { advance: 10.0 };
    let readers: [(&str, Reader); 2] = [
        ("the accessible text", |doc, view| {
            let shaper = MonoShaper { advance: 10.0 };
            bind(doc, view, |bound| {
                let blocks = bound.prepare(&shaper, (600.0, 400.0)).blocks;
                let heard = bound.a11y_snapshot(&blocks, (0.0, 0.0)).runs;
                heard.iter().filter(|r| r.value.contains("7777")).count()
            })
        }),
        ("a search", |doc, _| {
            let query = SearchQuery::new("7777");
            doc.read(|r| find_all_as_read(&r, &r.drawn(), &query, None).len())
                .unwrap()
        }),
    ];
    for (reader, read) in readers {
        let counts = Counts::default();
        let drawn = DrawByBlock::new(counts.clone()).reading_objects([COUNT]);
        let kit = Kit::rich_text().with(Feature::new("counts").drawn(drawn));
        let lines = vec!["paragraph"; PAGE_OF_PARAGRAPHS];
        let doc = document(&kit.unwrap(), &lines);
        let count_to = |count: Option<i64>| {
            let options = EditOptions::maintenance("count");
            doc.edit(options, |edit| match count {
                Some(count) => edit.object(COUNT).put(&["count"], count),
                None => edit.object(COUNT).create(),
            })
            .unwrap();
        };
        count_to(None);
        let mut view = open(&doc);
        bind(&doc, &mut view, |b| {
            drop(b.prepare(&shaper, (600.0, 400.0)))
        });
        counts.0.borrow_mut().clear();

        count_to(Some(7777));
        bind(&doc, &mut view, |b| {
            drop(b.prepare(&shaper, (600.0, 400.0)))
        });
        let asked = counts.0.borrow().len();
        assert!(
            asked < PAGE_OF_PARAGRAPHS,
            "{reader}: {asked} asked by the frame"
        );
        assert_eq!(read(&doc, &mut view), PAGE_OF_PARAGRAPHS, "{reader}");
    }
}

struct Years;
impl DrawnText for Years {
    fn runs(&self, doc: &Contents) -> Vec<DrawnRun> {
        let ends = doc.blocks().map(|block| block.text_range().end);
        ends.enumerate()
            .map(|(i, end)| DrawnRun::new(end, format!(" {}", 1999 + i)))
            .collect()
    }
}

#[test]
fn a_find_over_what_reads_leaves_out_the_runs_its_filter_refuses() {
    type Reads = fn(&DrawnRun) -> bool;
    let every: Reads = |_| true;
    let not_2000: Reads = |run| run.text != " 2000";
    let kit = Kit::rich_text().with(Feature::new("years").drawn(Years));
    let doc = document(&kit.unwrap(), &["ferry", "pier"]);
    let cases: [(&str, Reads, &str, usize); 5] = [
        ("every run reads", every, "1999", 1),
        ("every run reads", every, "2000", 1),
        ("a run it keeps", not_2000, "1999", 1),
        ("the run it refuses", not_2000, "2000", 0),
        ("across the refused run's letters", not_2000, "pier 2", 0),
    ];
    for (label, reads, text, expected) in cases {
        let query = SearchQuery::new(text);
        let found = doc.read(|r| find_all_as_read_where(&r, &r.drawn(), &query, None, &reads));
        assert_eq!(found.unwrap().len(), expected, "{label}: {text}");
    }
    let unfiltered = SearchQuery::new("pier 2");
    let found = doc.read(|r| find_all_as_read(&r, &r.drawn(), &unfiltered, None).len());
    assert_eq!(found.unwrap(), 1, "with no filter the drawn year reads on");
}

struct Folded(Rc<Cell<bool>>);
impl HiddenText for Folded {
    fn hidden(&self, doc: &Contents) -> Vec<HiddenRange> {
        let start = doc.block(0).map(|first| first.text_range().start);
        let folded = start.filter(|_| self.0.get());
        folded
            .map(|start| HiddenRange::omitted(Range::new(start, start + 6)))
            .into_iter()
            .collect()
    }
}

#[test]
fn a_hidden_text_providers_own_change_is_taken_in_at_a_redraw_and_the_caret_leaves_it() {
    let folded = Rc::new(Cell::new(false));
    let fold = Feature::new("fold").hide(Folded(folded.clone()));
    let doc = document(&Kit::rich_text().with(fold).unwrap(), &["ferry pier"]);
    let hidden = || doc.read(|r| r.hidden().spans().to_vec()).unwrap();
    let maintain = |step: Rewrite| doc.edit(EditOptions::maintenance("fold"), step).unwrap();
    maintain(|edit| edit.select(Selection::caret(4)));
    folded.set(true);
    assert!(hidden().is_empty(), "the answer is kept until a redraw");

    maintain(|edit| {
        edit.redraw();
        Ok(())
    });
    assert_eq!(hidden(), [Range::new(1, 7)]);
    let head = doc.read(|r| r.selection().head()).unwrap();
    assert!(
        [1, 7].contains(&head),
        "the caret at {head} left what is hidden"
    );
}
