use crate::support::schema_with_annotations;
use proseframe::document::{Plugin, PluginKey, Read, Request};
use proseframe::engine::{
    AtomElement, Command, Editor, Outcome, Rejection, Selection, SurfaceConfig,
};
use proseframe::model::MarkSpec;
use proseframe::model::testing;
use proseframe::model::{Annotation, InstanceId, Payload, Schema};

fn schema() -> Schema {
    schema_with_annotations(&["comment", "suggestion"])
}

fn config() -> SurfaceConfig {
    let mut config = SurfaceConfig::rich_text_for(proseframe::engine::Platform::Mac);
    config.annotations = SurfaceConfig::every_annotation_of(&schema());
    config
}

fn editor() -> Editor {
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, "hello world").unwrap();
    Editor::with_document(doc, config())
}

fn comment(body: &str) -> Annotation {
    Annotation::new("comment", Payload::new().with("body", body))
}

#[test]
fn annotate_the_selection_and_remove_it_again() {
    let mut ed = editor();
    ed.set_selection(Selection::new(7, 12)).unwrap();
    let out = ed
        .execute(Command::Annotate {
            range: None,
            annotation: comment("whose world?"),
        })
        .unwrap();
    let Outcome::Applied(applied) = out else {
        panic!("{out:?}");
    };
    let id = applied.instance.expect("the new annotation's id");
    assert_eq!(id.family(), "comment");
    assert_eq!(ed.document().annotations().len(), 1);
    let annotated = ed.document().annotation(&id).unwrap();
    assert_eq!(annotated.payload().str("body"), Some("whose world?"));
    assert_eq!(annotated.range.unwrap().start, 7);

    ed.execute(Command::Undo).unwrap();
    assert!(ed.document().annotations().is_empty());
    ed.execute(Command::Redo).unwrap();
    assert_eq!(ed.document().annotations().len(), 1);

    ed.execute(Command::RemoveAnnotation(id.clone())).unwrap();
    assert!(ed.document().annotations().is_empty());
    assert_eq!(
        ed.execute(Command::RemoveAnnotation(id.clone())).unwrap(),
        Outcome::Rejected(Rejection::UnknownAnnotation(id)),
        "removing it twice is a rejection, not a crash"
    );
}

#[test]
fn annotate_takes_an_explicit_range() {
    let mut ed = editor();
    let out = ed
        .execute(Command::Annotate {
            range: Some((1..6).into()),
            annotation: comment("greeting"),
        })
        .unwrap();
    assert!(matches!(out, Outcome::Applied(_)));
    assert_eq!(
        ed.document().annotations()[0].range.unwrap().end,
        6,
        "the range given, not the caret"
    );
}

#[test]
fn a_surface_gates_annotations_per_kind() {
    let mut config = config();
    config.annotations = ["comment"].into_iter().map(str::to_owned).collect();
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, "hello world").unwrap();
    let mut ed = Editor::with_document(doc, config);
    ed.set_selection(Selection::new(1, 6)).unwrap();

    assert!(matches!(
        ed.execute(Command::Annotate {
            range: None,
            annotation: comment("fine"),
        })
        .unwrap(),
        Outcome::Applied(_)
    ));
    assert_eq!(
        ed.execute(Command::Annotate {
            range: None,
            annotation: Annotation::of_kind("suggestion"),
        })
        .unwrap(),
        Outcome::Rejected(Rejection::AnnotationsDisabled("suggestion".into())),
        "suggestions are not in this surface's set"
    );

    let id = ed.document().annotations()[0].id.clone();
    let foreign = InstanceId::from_parts("suggestion", id.instance());
    assert_eq!(
        ed.execute(Command::RemoveAnnotation(foreign)).unwrap(),
        Outcome::Rejected(Rejection::AnnotationsDisabled("suggestion".into()))
    );
}

#[test]
fn an_undeclared_kind_is_rejected() {
    let mut config = config();
    config.annotations.insert("highlight".into());
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, "hello world").unwrap();
    let mut ed = Editor::with_document(doc, config);
    ed.set_selection(Selection::new(1, 6)).unwrap();
    assert_eq!(
        ed.execute(Command::Annotate {
            range: None,
            annotation: Annotation::of_kind("highlight"),
        })
        .unwrap(),
        Outcome::Rejected(Rejection::UnknownAnnotationKind("highlight".into()))
    );
}

#[test]
fn annotating_nothing_is_rejected() {
    let mut ed = editor();
    ed.set_selection(Selection::caret(3)).unwrap();
    assert_eq!(
        ed.execute(Command::Annotate {
            range: None,
            annotation: comment("hm"),
        })
        .unwrap(),
        Outcome::Rejected(Rejection::NothingSelected)
    );
}

#[test]
fn a_plugin_sees_annotate_as_an_ordinary_command() {
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Default)]
    struct Log {
        seen: Vec<String>,
        made: Vec<InstanceId>,
    }

    struct Watcher {
        log: Rc<RefCell<Log>>,
        veto: bool,
    }

    impl Plugin for Watcher {
        fn allows(&self, request: &Request<'_>, _doc: &Read<'_>) -> Result<(), Rejection> {
            if let Some(Command::Annotate { annotation, .. }) = request.command() {
                self.log.borrow_mut().seen.push(annotation.kind.clone());
                if self.veto {
                    return Err(Rejection::AnnotationsDisabled(annotation.kind.clone()));
                }
            }
            Ok(())
        }
        fn finished(&mut self, _request: &Request<'_>, out: &Outcome, _doc: &Read<'_>) {
            if let Outcome::Applied(applied) = out
                && let Some(id) = &applied.instance
            {
                self.log.borrow_mut().made.push(id.clone());
            }
        }
    }

    static WATCHER: PluginKey<Watcher> = PluginKey::new("watcher");

    let log = Rc::new(RefCell::new(Log::default()));
    let mut ed = editor();
    ed.install(
        &WATCHER,
        Watcher {
            log: Rc::clone(&log),
            veto: true,
        },
    )
    .unwrap();
    ed.set_selection(Selection::new(1, 6)).unwrap();
    let out = ed
        .execute(Command::Annotate {
            range: None,
            annotation: comment("no"),
        })
        .unwrap();
    assert!(matches!(out, Outcome::Rejected(_)), "the plugin vetoed it");
    assert_eq!(log.borrow().seen, vec!["comment"]);
    assert!(log.borrow().made.is_empty());
    assert!(ed.document().annotations().is_empty());

    ed.uninstall(&WATCHER);
    ed.install(
        &WATCHER,
        Watcher {
            log: Rc::clone(&log),
            veto: false,
        },
    )
    .unwrap();
    ed.execute(Command::Annotate {
        range: None,
        annotation: comment("yes"),
    })
    .unwrap();
    assert_eq!(log.borrow().made.len(), 1);
    assert_eq!(
        ed.document()
            .annotation(&log.borrow().made[0])
            .unwrap()
            .payload()
            .str("body"),
        Some("yes")
    );
}

#[test]
fn an_annotation_round_trips_through_the_fragment_and_through_html() {
    let mut ed = editor();
    ed.execute(Command::Annotate {
        range: Some((7..12).into()),
        annotation: comment("whose world?"),
    })
    .unwrap();
    ed.set_selection(Selection::new(1, 12)).unwrap();
    let payload = ed.copy_selection().expect("a payload");

    let fragment = payload.fragment.as_ref().unwrap();
    assert_eq!(fragment.annotations.len(), 1);
    let annotation = &fragment.annotations[0];
    assert_eq!(annotation.kind, "comment");
    assert_eq!(annotation.payload.str("body"), Some("whose world?"));
    let covered: String = fragment.blocks[0]
        .runs
        .iter()
        .filter(|r| r.annotations.contains(&annotation.id))
        .map(|r| r.text.as_str())
        .collect();
    assert_eq!(covered, "world");

    let html = payload.html.as_deref().unwrap();
    assert!(
        html.contains("data-annotation=\"comment\""),
        "the default spelling: {html}"
    );
    assert!(
        html.contains("data-attr-body=\"whose world?\" data-annotation-type-body=\"str\""),
        "the payload's scalars, with their kinds: {html}"
    );
    assert!(
        html.contains(">world</span>"),
        "wrapping the content: {html}"
    );

    let mut target = editor();
    target.set_selection(Selection::caret(12)).unwrap();
    target.execute(Command::Paste(payload.clone())).unwrap();
    let made: Vec<_> = target.document().annotations();
    assert_eq!(made.len(), 1, "{made:?}");
    assert_eq!(made[0].payload().str("body"), Some("whose world?"));
    assert_eq!(
        target.document().text_range(made[0].range.unwrap()),
        "world"
    );

    let mut from_html = editor();
    from_html.set_selection(Selection::caret(12)).unwrap();
    from_html
        .execute(Command::Paste(proseframe::engine::ClipboardPayload {
            text: payload.text.clone(),
            html: payload.html.clone(),
            fragment: None,
        }))
        .unwrap();
    let made = from_html.document().annotations();
    assert_eq!(made.len(), 1, "{made:?}");
    assert_eq!(made[0].payload().str("body"), Some("whose world?"));
    assert_eq!(
        from_html.document().text_range(made[0].range.unwrap()),
        "world"
    );
}

#[test]
fn a_kind_named_code_travels_like_any_other() {
    let mut schema = schema();
    schema.add_mark(MarkSpec::flag("code").annotated()).unwrap();
    let editor_with = |text: &str| {
        let mut doc = testing::fresh_with_schema(schema.clone());
        doc.insert(1, text).unwrap();
        let mut config = config();
        config.annotations = SurfaceConfig::every_annotation_of(&schema);
        Editor::with_document(doc, config)
    };
    let mut ed = editor_with("hello world");
    ed.execute(Command::Annotate {
        range: Some((7..12).into()),
        annotation: Annotation::new("code", Payload::new().with("label", "place")),
    })
    .unwrap();
    ed.set_selection(Selection::new(1, 12)).unwrap();
    let payload = ed.copy_selection().unwrap();

    let fragment = payload.fragment.as_ref().unwrap();
    assert_eq!(fragment.annotations.len(), 1);
    assert_eq!(fragment.annotations[0].kind, "code");
    let html = payload.html.as_deref().unwrap();
    assert!(html.contains("data-annotation=\"code\""), "{html}");

    let pasted = |payload: proseframe::engine::ClipboardPayload, ed: &mut Editor| {
        let end = ed.document().len();
        ed.set_selection(Selection::caret(end)).unwrap();
        ed.execute(Command::Paste(payload)).unwrap();
        ed.document()
            .annotations()
            .iter()
            .filter(|a| a.kind() == "code")
            .map(|a| {
                (
                    ed.document().text_range(a.range.unwrap()),
                    a.payload().str("label").map(str::to_owned),
                )
            })
            .collect::<Vec<_>>()
    };
    let world = ("world".to_owned(), Some("place".to_owned()));
    assert_eq!(
        pasted(payload.clone(), &mut ed),
        vec![world.clone(), world.clone()]
    );
    assert_eq!(
        pasted(payload.clone(), &mut editor_with("x")),
        vec![world.clone()]
    );
    let html_only = proseframe::engine::ClipboardPayload {
        text: payload.text.clone(),
        html: payload.html.clone(),
        fragment: None,
    };
    assert_eq!(pasted(html_only, &mut editor_with("x")), vec![world]);
}

#[test]
fn pasting_a_kind_the_surface_refuses_keeps_the_text() {
    let mut ed = editor();
    ed.execute(Command::Annotate {
        range: Some((7..12).into()),
        annotation: comment("hm"),
    })
    .unwrap();
    ed.set_selection(Selection::new(1, 12)).unwrap();
    let payload = ed.copy_selection().unwrap();

    let mut config = config();
    config.annotations.remove("comment");
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, "hello world").unwrap();
    let mut target = Editor::with_document(doc, config);
    target.set_selection(Selection::caret(12)).unwrap();
    target.execute(Command::Paste(payload)).unwrap();

    assert!(target.document().annotations().is_empty());
    assert!(
        target.document().text().ends_with("hello world"),
        "the words survive: {:?}",
        target.document().text()
    );
}

#[test]
fn one_id_on_disjoint_stretches_pastes_as_one_annotation_each() {
    fn wrap(text: &str) -> String {
        format!(
            "<span data-annotation=\"comment\" data-annotation-id=\"s\"              data-attr-body=\"hm\" data-annotation-type-body=\"str\">{text}</span>"
        )
    }
    fn paste(html: String) -> Editor {
        let mut ed = editor();
        ed.set_selection(Selection::new(1, 12)).unwrap();
        ed.execute(Command::Paste(proseframe::engine::ClipboardPayload {
            text: String::new(),
            html: Some(html),
            fragment: None,
        }))
        .unwrap();
        ed
    }

    let ed = paste(format!("<p>{}GAP{}</p>", wrap("A"), wrap("E")));
    let made = ed.document().annotations();
    assert_eq!(made.len(), 2, "{made:?}");
    let covered: Vec<String> = made
        .iter()
        .map(|a| ed.document().text_range(a.range.unwrap()))
        .collect();
    assert_eq!(covered, ["A", "E"], "nothing is said about the gap");
    assert!(made.iter().all(|a| a.payload().str("body") == Some("hm")));
    assert_ne!(made[0].id, made[1].id, "each is its own annotation");

    let ed = paste(format!("<p>{}</p><p>{}</p>", wrap("one"), wrap("two")));
    let made = ed.document().annotations();
    assert_eq!(made.len(), 1, "{made:?}");
    let covered = ed.document().text_range(made[0].range.unwrap());
    assert!(
        covered.starts_with("one") && covered.ends_with("two"),
        "one stretch across the break: {covered:?}"
    );
}

#[test]
fn nested_annotations_are_written_by_containment() {
    let mut ed = editor();
    ed.execute(Command::Annotate {
        range: Some((1..12).into()),
        annotation: comment("outer"),
    })
    .unwrap();
    ed.execute(Command::Annotate {
        range: Some((4..8).into()),
        annotation: comment("inner"),
    })
    .unwrap();
    ed.set_selection(Selection::new(1, 12)).unwrap();
    let html = ed.copy_selection().unwrap().html.unwrap();

    assert_eq!(
        html.matches("data-attr-body=\"outer\"").count(),
        1,
        "the outer wrapper opens once: {html}"
    );
    assert_eq!(
        html.matches("data-attr-body=\"inner\"").count(),
        1,
        "{html}"
    );
    let outer = html.find("data-attr-body=\"outer\"").unwrap();
    let inner = html.find("data-attr-body=\"inner\"").unwrap();
    assert!(outer < inner, "the container opens first: {html}");
}

#[test]
fn an_annotation_lands_on_its_text_when_atoms_paste_as_fallback_text() {
    let mut schema = schema();
    schema.add_mark(MarkSpec::flag("mention").atomic()).unwrap();
    let mut doc = testing::fresh_with_schema(schema.clone());
    doc.insert(1, "a bc").unwrap();
    doc.insert_atom(2, "mention", &Payload::new().with("text", "@kim"))
        .unwrap();
    let mut config = config();
    config.annotations = SurfaceConfig::every_annotation_of(&schema);
    let mut ed = Editor::with_document(doc, config);
    assert_eq!(ed.document().text_range(4..6), "bc");
    ed.execute(Command::Annotate {
        range: Some((4..6).into()),
        annotation: comment("on bc"),
    })
    .unwrap();
    ed.set_selection(Selection::new(1, 6)).unwrap();
    let payload = ed.copy_selection().unwrap();

    ed.config_mut().atoms = false;
    let end = ed.document().len();
    ed.set_selection(Selection::caret(end)).unwrap();
    ed.execute(Command::Paste(payload)).unwrap();

    let doc = ed.document();
    let texts: Vec<String> = doc
        .annotations()
        .iter()
        .filter_map(|a| a.range.map(|r| doc.text_range(r)))
        .collect();
    assert_eq!(
        texts,
        vec!["bc".to_owned(), "bc".to_owned()],
        "{}",
        doc.text()
    );
}

struct Comments;

impl proseframe::engine::InstanceCodec for Comments {
    fn wrap(&self, annotation: &proseframe::model::FragmentAnnotation) -> Option<AtomElement> {
        Some(
            AtomElement::new("mark")
                .attr("class", "note")
                .attr("title", annotation.payload.str("body").unwrap_or_default()),
        )
    }
    fn claims(&self, tag: &str, attrs: &[(String, String)]) -> bool {
        tag == "mark" && attrs.iter().any(|(k, v)| k == "class" && v == "note")
    }
    fn parse_wrap(
        &self,
        _tag: &str,
        attrs: &[(String, String)],
    ) -> Option<proseframe::model::FragmentAnnotation> {
        let title = attrs.iter().find(|(k, _)| k == "title")?.1.clone();
        Some(proseframe::model::FragmentAnnotation {
            kind: "comment".into(),
            id: format!("note-{title}"),
            payload: Payload::new().with("body", title.as_str()),
        })
    }
}

struct Chapters;

impl proseframe::engine::InstanceCodec for Chapters {
    fn claims(&self, tag: &str, _attrs: &[(String, String)]) -> bool {
        tag == "mark"
    }
    fn parse_html(
        &self,
        _tag: &str,
        _attrs: &[(String, String)],
        text: &str,
    ) -> Option<proseframe::model::FragmentAtom> {
        Some(proseframe::model::FragmentAtom::new(
            "chapter",
            proseframe::model::Payload::new().with("text", text),
        ))
    }
}

struct Citations;

impl proseframe::engine::InstanceCodec for Citations {
    fn claims(&self, tag: &str, attrs: &[(String, String)]) -> bool {
        tag == "mark" && attrs.iter().any(|(k, _)| k == "data-cite")
    }
    fn parse_html(
        &self,
        _tag: &str,
        attrs: &[(String, String)],
        text: &str,
    ) -> Option<proseframe::model::FragmentAtom> {
        let key = attrs.iter().find(|(k, _)| k == "data-cite")?.1.clone();
        Some(proseframe::model::FragmentAtom::new(
            "citation",
            proseframe::model::Payload::new()
                .with("text", text)
                .with("key", key.as_str()),
        ))
    }
}

#[test]
fn every_claiming_codec_is_asked_not_the_first_one_registered() {
    use std::rc::Rc;

    let mut schema = schema();
    schema
        .add_mark(proseframe::model::MarkSpec::flag("citation").atomic())
        .unwrap();
    let mut codecs = proseframe::engine::AtomCodecs::none();
    codecs.set("chapter", Rc::new(Chapters));
    codecs.set("comment", Rc::new(Comments));
    codecs.set("citation", Rc::new(Citations));

    let (blocks, annotations, _) = proseframe::engine::html::from_html_fragment(
        "<p><mark class=\"note\" title=\"whose world?\">world</mark></p>",
        &schema,
        &codecs,
    );
    assert_eq!(annotations.len(), 1, "{annotations:?}");
    assert_eq!(annotations[0].kind, "comment");
    assert_eq!(annotations[0].payload.str("body"), Some("whose world?"));
    assert_eq!(blocks[0].runs.len(), 1, "{blocks:?}");
    assert!(blocks[0].runs[0].atom.is_none(), "{blocks:?}");

    let (blocks, annotations, _) = proseframe::engine::html::from_html_fragment(
        "<p><mark data-cite=\"smith\">Smith 1999</mark></p>",
        &schema,
        &codecs,
    );
    assert!(annotations.is_empty(), "{annotations:?}");
    let atom = blocks[0].runs[0].atom.as_ref().expect("an atom");
    assert_eq!(atom.family, "citation", "{blocks:?}");
    assert_eq!(atom.meta.str("key"), Some("smith"));
}

#[test]
fn a_claimed_element_the_codec_declines_keeps_what_it_wrapped() {
    use std::rc::Rc;

    let mut codecs = proseframe::engine::AtomCodecs::none();
    codecs.set("comment", Rc::new(Comments));
    let (blocks, annotations, _) = proseframe::engine::html::from_html_fragment(
        "<p><mark class=\"note\">no title <strong>here</strong> at all</mark></p>",
        &schema(),
        &codecs,
    );
    assert!(annotations.is_empty(), "{annotations:?}");
    assert_eq!(blocks.len(), 1, "{blocks:?}");
    let texts: Vec<String> = blocks[0].runs.iter().map(|run| run.plain_text()).collect();
    assert_eq!(texts, ["no title ", "here", " at all"], "{blocks:?}");
    assert!(
        blocks[0].runs[1]
            .formatting
            .iter()
            .any(|mark| mark.name == "bold"),
        "the markup inside is kept: {blocks:?}"
    );
}

#[test]
fn a_codec_writes_and_claims_its_own_wrapper() {
    use std::rc::Rc;

    let mut ed = editor();
    ed.register_atom_codec("comment", Rc::new(Comments));
    ed.execute(Command::Annotate {
        range: Some((7..12).into()),
        annotation: comment("whose world?"),
    })
    .unwrap();
    ed.set_selection(Selection::new(1, 12)).unwrap();
    let payload = ed.copy_selection().unwrap();
    let html = payload.html.as_deref().unwrap();
    assert!(
        html.contains("<mark class=\"note\" title=\"whose world?\">world</mark>"),
        "{html}"
    );

    let mut target = editor();
    target.register_atom_codec("comment", Rc::new(Comments));
    target.set_selection(Selection::caret(12)).unwrap();
    target
        .execute(Command::Paste(proseframe::engine::ClipboardPayload {
            text: payload.text.clone(),
            html: payload.html.clone(),
            fragment: None,
        }))
        .unwrap();
    let made = target.document().annotations();
    assert_eq!(made.len(), 1, "{made:?}");
    assert_eq!(made[0].payload().str("body"), Some("whose world?"));
    assert_eq!(
        target.document().text_range(made[0].range.unwrap()),
        "world"
    );
}

#[test]
fn an_annotation_over_a_selected_rule_covers_nothing() {
    for leading in [true, false] {
        let mut ed = editor();
        let pos = if leading { 1 } else { ed.document().len() };
        ed.execute(Command::MoveTo { pos, extend: false }).unwrap();
        ed.execute(Command::InsertHorizontalRule).unwrap();
        let rule = (0..ed.document().block_count())
            .find(|&i| ed.document().block(i).unwrap().block.type_name == "horizontal-rule")
            .expect("a rule");
        let at = ed.document().block(rule).unwrap().range.start;
        assert_eq!(at == 0, leading);
        ed.execute(Command::SelectNode {
            pos: at,
            level: None,
        })
        .unwrap();
        let cmd = Command::Annotate {
            range: None,
            annotation: comment("b"),
        };
        let spans = ed.document().spans();
        assert!(ed.can(&cmd));
        let out = ed.execute(cmd).unwrap();
        assert!(out.is_applied(), "{out:?}");
        assert_eq!(ed.document().spans(), spans);
        assert!(ed.document().annotations().is_empty());
    }
}

#[test]
fn a_case_change_keeps_the_annotations_over_the_words_it_recases() {
    let mut ed = editor();
    let whole = ed
        .document_mut()
        .annotate(7..12, &comment("whose?"))
        .unwrap();
    let part = ed
        .document_mut()
        .annotate(3..9, &comment("which?"))
        .unwrap();
    ed.set_selection(Selection::new(1, 12)).unwrap();
    let out = ed
        .execute(Command::TransformCase(proseframe::engine::Case::Title))
        .unwrap();
    assert!(matches!(out, Outcome::Applied(_)), "{out:?}");
    assert_eq!(ed.document().block_text(0).unwrap(), "Hello World");
    let range = |ed: &Editor, id: &InstanceId| ed.document().annotation(id).unwrap().range;
    assert_eq!(range(&ed, &whole), Some((7..12).into()));
    assert_eq!(range(&ed, &part), Some((3..9).into()));
    assert_eq!(ed.document().annotations().len(), 2);
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.document().block_text(0).unwrap(), "hello world");
    assert_eq!(range(&ed, &whole), Some((7..12).into()));
}
