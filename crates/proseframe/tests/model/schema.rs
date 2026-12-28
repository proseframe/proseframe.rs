use crate::model::common;

#[cfg(feature = "automerge")]
use automerge::transaction::Transactable;
#[cfg(feature = "automerge")]
use automerge::{AutoCommit, ObjType, ROOT, TextEncoding};
use common::{check_cache, doc_with, show};
#[cfg(feature = "automerge")]
use proseframe::model::Document;
use proseframe::model::testing;
use proseframe::model::{
    Annotation, AttrKind, AttrSpec, Block, BlockContent, BlockSpec, BlockType, Expansion,
    InstanceKind, Mark, MarkSpec, ModelError, Schema, SchemaError, Span, UNKNOWN_MARK_ATTR,
    builtin,
};

#[test]
fn builtin_schema_reproduces_the_text_blocks_the_atoms_and_six_marks() {
    let schema = Schema::builtin();
    assert_eq!(schema.default_block().name, builtin::PARAGRAPH);
    let names: Vec<&str> = schema.blocks().map(|b| b.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            builtin::BLOCKQUOTE,
            builtin::CODE_BLOCK,
            builtin::HEADING,
            builtin::HORIZONTAL_RULE,
            builtin::IMAGE,
            builtin::ORDERED_ITEM,
            builtin::PARAGRAPH,
            builtin::TABLE,
            builtin::BULLET_ITEM,
        ]
    );
    assert_eq!(
        schema.block(builtin::HORIZONTAL_RULE).unwrap().content,
        BlockContent::Atom
    );
    assert_eq!(
        schema.block(builtin::IMAGE).unwrap().content,
        BlockContent::Atom
    );
    assert!(
        schema
            .block(builtin::IMAGE)
            .unwrap()
            .attr_spec("src")
            .unwrap()
            .default
            .is_none()
    );
    assert_eq!(
        schema.block(builtin::BLOCKQUOTE).unwrap().content,
        BlockContent::Container
    );
    assert!(schema.block(builtin::CODE_BLOCK).unwrap().code_like);
    assert!(schema.block(builtin::BULLET_ITEM).unwrap().can_be_parent);
    assert!(schema.block(builtin::PARAGRAPH).unwrap().block_rules);
    let marks: Vec<&str> = schema.marks().map(|m| m.name.as_str()).collect();
    assert_eq!(
        marks,
        vec![
            "bold",
            "code",
            "italic",
            "link",
            "small-caps",
            "strikethrough",
            "subscript",
            "superscript",
            "underline"
        ]
    );
    assert_eq!(schema.mark("code").unwrap().expansion, Expansion::After);
    assert_eq!(schema.mark("bold").unwrap().expansion, Expansion::After);
    assert!(schema.mark("code").unwrap().inclusive);
    assert!(schema.mark("code").unwrap().exitable);
    assert!(schema.mark("bold").unwrap().inclusive);
    assert!(!schema.mark("bold").unwrap().exitable);
    assert!(schema.mark("bold").unwrap().keep_on_split);
    assert!(schema.mark("link").unwrap().inclusive);
    assert!(schema.mark("link").unwrap().exitable);
    assert!(!schema.mark("link").unwrap().keep_on_split);
    assert!(schema.mark("link").unwrap().toggle_extends_empty_range);
    assert!(schema.inclusive_for("bold"));
    assert!(!schema.inclusive_for("code:abc"));
    assert!(schema.inclusive_for("nobody-knows"));
    assert!(!schema.keep_on_split_for("code:abc"));
    assert_eq!(
        schema
            .mark("link")
            .unwrap()
            .attr
            .as_ref()
            .map(|a| a.key.as_str()),
        Some("href")
    );
    assert_eq!(
        schema.instanced_marks().count(),
        0,
        "the built-in schema declares no instanced family"
    );
    assert_eq!(schema.expansion_for("code:abc"), Expansion::None);
    assert_eq!(schema.expansion_for("nobody-knows"), Expansion::After);
}

#[test]
fn a_mark_type_is_changed_only_by_a_spec_the_schema_checks() {
    let mut schema = Schema::builtin();
    let bold = schema.mark(builtin::BOLD).unwrap().clone();
    schema.replace_mark(bold.clone().inclusive(false)).unwrap();
    assert!(!schema.mark(builtin::BOLD).unwrap().inclusive);
    assert_eq!(
        schema.replace_mark(bold.instanced()).err(),
        Some(SchemaError::UnknownMark(builtin::BOLD.to_owned()))
    );
    assert!(schema.instanced_mark(builtin::BOLD).is_none());
    assert_eq!(
        schema.replace_mark(MarkSpec::flag("nope")).err(),
        Some(SchemaError::UnknownMark("nope".to_owned()))
    );
    assert_eq!(
        schema.replace_mark(MarkSpec::flag("a:b")).err(),
        Some(SchemaError::InvalidName("a:b".to_owned()))
    );
}

#[test]
fn a_link_protocol_is_a_scheme_name_kept_once_in_lower_case() {
    let mut schema = Schema::builtin();
    assert!(schema.link_protocols().is_empty());
    schema.add_link_protocol("Git").unwrap();
    schema.add_link_protocol("git").unwrap();
    schema.add_link_protocol("web+app").unwrap();
    assert_eq!(schema.link_protocols(), ["git", "web+app"]);
    for bad in ["", "1git", "git:", "my scheme"] {
        assert_eq!(
            schema.add_link_protocol(bad).err(),
            Some(SchemaError::InvalidName(bad.to_owned()))
        );
    }
}

#[test]
fn blocks_are_validated_against_the_schema() {
    if !testing::skip_unless_persist() {
        return;
    }
    let mut d = doc_with("x");
    let end = d.len();
    let err = |r: proseframe::model::Result<()>| match r {
        Err(ModelError::Schema(e)) => e,
        other => panic!("expected a schema error, got {other:?}"),
    };
    assert_eq!(
        err(d.split_block(end, Block::new("sidenote"))),
        SchemaError::UnknownBlock("sidenote".into())
    );
    assert_eq!(
        err(d.split_block(end, Block::new(builtin::BLOCKQUOTE))),
        SchemaError::ContainerAsBlock(builtin::BLOCKQUOTE.into())
    );
    assert_eq!(
        err(d.split_block(end, Block::new(builtin::PARAGRAPH).within(builtin::HEADING))),
        SchemaError::NotAParent {
            block: builtin::PARAGRAPH.into(),
            parent: builtin::HEADING.into()
        }
    );
    assert!(matches!(
        err(d.split_block(end, Block::new(builtin::HEADING).with_attr("level", 9_i64))),
        SchemaError::InvalidAttr { .. }
    ));
    assert!(matches!(
        err(d.split_block(end, Block::new(builtin::HEADING).with_attr("level", "two"))),
        SchemaError::InvalidAttr { .. }
    ));
    assert_eq!(
        err(d.split_block(
            end,
            Block::new(builtin::PARAGRAPH).with_attr("indent", "left")
        )),
        SchemaError::UnknownAttr {
            owner: builtin::PARAGRAPH.into(),
            key: "indent".into()
        }
    );
    assert_eq!(d.undo_depth(), 0, "rejected edits leave no trace");

    let quoted_item = Block::new(builtin::ORDERED_ITEM)
        .within(builtin::BLOCKQUOTE)
        .within(builtin::BULLET_ITEM);
    d.split_block(end, quoted_item.clone()).unwrap();
    assert_eq!(d.block(1).unwrap().block, quoted_item);
    assert_eq!(d.spans()[2], Span::Block(quoted_item.clone()));
    d.set_block_type(1, Block::new(builtin::HEADING)).unwrap();
    assert_eq!(d.block(1).unwrap().block.int_attr("level"), None);
    assert_eq!(d.block(1).unwrap().block, Block::new(builtin::HEADING));
    check_cache(&d);
    let reloaded = testing::reload(&d.save().unwrap(), Schema::builtin()).unwrap();
    assert_eq!(reloaded.spans(), d.spans());
}

#[test]
fn marks_are_validated_and_encoded_through_the_schema() {
    let mut d = doc_with("hello");
    let link = Mark::with_attr("link", "href", "https://a.test");
    d.set_mark(1..3, &link, true).unwrap();
    assert_eq!(d.marks_at(1), [link.clone()].into_iter().collect());
    assert_eq!(
        d.marks_at(1),
        [Mark::with_attr(builtin::LINK, "href", "https://a.test")]
            .into_iter()
            .collect()
    );
    assert!(matches!(
        d.set_mark(1..3, &Mark::with_attr("bold", "weight", 700_i64), true),
        Err(ModelError::Schema(SchemaError::UnknownAttr { .. }))
    ));
    assert!(matches!(
        d.set_mark(1..3, &Mark::flag("link"), true),
        Err(ModelError::Schema(SchemaError::MissingAttr { .. }))
    ));
    assert!(matches!(
        d.set_mark(1..3, &Mark::flag("code:xyz"), true),
        Err(ModelError::Schema(SchemaError::InvalidName(_)))
    ));
    d.set_mark(
        3..5,
        &Mark::with_attr("highlight", UNKNOWN_MARK_ATTR, "yellow"),
        true,
    )
    .unwrap();
    assert_eq!(
        d.marks_at(3),
        [Mark::with_attr("highlight", UNKNOWN_MARK_ATTR, "yellow")]
            .into_iter()
            .collect()
    );
    assert_eq!(
        d.marks_at(3),
        [Mark::with_attr("highlight", "value", "yellow")]
            .into_iter()
            .collect()
    );
    check_cache(&d);
}

fn custom_schema() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_block(
            BlockSpec::atom("figure")
                .attr(AttrSpec::new("src", AttrKind::Str))
                .attr(AttrSpec::new("alt", AttrKind::Str).with_default("")),
        )
        .unwrap()
        .add_block(BlockSpec::container("aside"))
        .unwrap()
        .add_mark(
            MarkSpec::with_attr("citation", AttrSpec::new("id", AttrKind::Str))
                .expansion(Expansion::None),
        )
        .unwrap()
        .add_mark(MarkSpec::flag("highlight").excludes(["bold", "citation"]))
        .unwrap();
    schema
}

#[test]
fn an_atom_block_refuses_text_but_not_an_empty_insert() {
    let mut d = doc_with("one");
    let end = d.len();
    d.split_block(end, Block::new(builtin::HORIZONTAL_RULE))
        .unwrap();
    assert!(matches!(
        d.insert(end + 1, "x"),
        Err(ModelError::AtomBlock(1))
    ));
    let depth = d.undo_depth();
    assert!(d.insert(end + 1, "").is_ok());
    assert_eq!(show(&d), "|one|");
    assert_eq!(d.undo_depth(), depth, "an empty insert records no entry");
    check_cache(&d);
}

#[test]
fn a_custom_schema_adds_blocks_and_marks() {
    if !testing::skip_unless_persist() || !testing::skip_unless_merge() {
        return;
    }
    let mut d = testing::fresh_with_schema(custom_schema());
    d.insert(1, "Figure one").unwrap();
    let end = d.len();
    d.split_block(end, Block::new("figure").with_attr("src", "a.png"))
        .unwrap();
    assert!(matches!(
        d.insert(end + 1, "caption"),
        Err(ModelError::AtomBlock(1))
    ));
    d.split_block(end + 1, Block::new(builtin::PARAGRAPH).within("aside"))
        .unwrap();
    d.insert(end + 2, "An aside.").unwrap();
    assert_eq!(show(&d), "|Figure one||An aside.");
    assert_eq!(
        d.block(1).unwrap().block,
        Block::new("figure").with_attr("src", "a.png")
    );
    assert_eq!(d.block(2).unwrap().block.parent(), Some("aside"));

    d.set_mark(1..7, &Mark::flag(builtin::BOLD), true).unwrap();
    d.set_mark(1..4, &Mark::with_attr("citation", "id", "smith2020"), true)
        .unwrap();
    assert_eq!(
        d.marks_at(1),
        [
            Mark::flag(builtin::BOLD),
            Mark::with_attr("citation", "id", "smith2020")
        ]
        .into_iter()
        .collect()
    );
    d.set_mark(4..7, &Mark::with_attr("citation", "id", "jones2021"), true)
        .unwrap();
    assert_eq!(
        d.marks_at(4),
        [
            Mark::flag("bold"),
            Mark::with_attr("citation", "id", "jones2021")
        ]
        .into_iter()
        .collect()
    );
    d.set_mark(2..6, &Mark::flag("highlight"), true).unwrap();
    assert_eq!(
        d.marks_at(3),
        [Mark::flag("highlight")].into_iter().collect(),
        "highlight excludes bold and citation"
    );
    assert_eq!(
        d.marks_at(1),
        [
            Mark::flag("bold"),
            Mark::with_attr("citation", "id", "smith2020")
        ]
        .into_iter()
        .collect()
    );
    check_cache(&d);
    let undo = d.undo_depth();
    d.undo().unwrap();
    assert_eq!(d.undo_depth(), undo - 1);
    assert_eq!(
        d.marks_at(3),
        [
            Mark::flag("bold"),
            Mark::with_attr("citation", "id", "smith2020")
        ]
        .into_iter()
        .collect(),
        "undoing the highlight restores what it excluded"
    );
    check_cache(&d);

    let bytes = d.save().unwrap();
    let plain = testing::reload(&bytes, Schema::builtin()).unwrap();
    assert_eq!(plain.block(1).unwrap().block.type_name, "figure");
    assert!(plain.schema().block("figure").is_none());
    let custom = testing::reload(&bytes, custom_schema()).unwrap();
    assert_eq!(custom.spans(), d.spans());
    assert!(d.fork().unwrap().schema().block("figure").is_some());
}

#[cfg(feature = "automerge")]
fn foreign_document() -> Vec<u8> {
    let mut doc = AutoCommit::new_with_encoding(TextEncoding::UnicodeCodePoint);
    doc.put(ROOT, "id", "foreign-fixture").unwrap();
    let content = doc.put_object(ROOT, "content", ObjType::Text).unwrap();
    doc.put_object(ROOT, "meta", ObjType::Map).unwrap();
    let blocks: [(&[(&str, automerge::ScalarValue)], &str); 4] = [
        (&[("type", "paragraph".into())], "Body"),
        (
            &[("type", "paragraph".into()), ("kind", "warning".into())],
            "Careful",
        ),
        (&[("type", "list_item".into()), ("depth", 1.into())], "item"),
        (&[], "untyped"),
    ];
    let mut pos = 0;
    for (attrs, text) in blocks {
        let marker = doc.split_block(&content, pos).unwrap();
        for (key, value) in attrs {
            doc.put(&marker, *key, value.clone()).unwrap();
        }
        pos += 1;
        doc.splice_text(&content, pos, 0, text).unwrap();
        pos += text.chars().count();
    }
    doc.commit();
    doc.save()
}

#[cfg(feature = "automerge")]
fn marker_keys(bytes: &[u8], index: usize) -> std::collections::BTreeMap<String, String> {
    let store = proseframe::store::automerge::AutomergeStore::load(bytes).unwrap();
    use proseframe::adapter::store::Store;
    let map = store
        .spans()
        .into_iter()
        .filter_map(|span| match span {
            proseframe::adapter::store::Segment::Block { map, .. } => Some(map),
            _ => None,
        })
        .nth(index)
        .unwrap();
    map.iter()
        .map(|(key, value)| (key.clone(), format!("{value:?}")))
        .collect()
}

#[cfg(feature = "automerge")]
#[test]
fn a_document_another_writer_made_opens_and_reads_its_markers_as_they_are() {
    if !testing::skip_unless_store("automerge") {
        return;
    }
    let d = Document::load(&foreign_document()).unwrap();
    assert_eq!(show(&d), "|Body|Careful|item|untyped");
    let blocks: Vec<Block> = d.blocks().map(|b| b.block).collect();
    assert_eq!(
        blocks,
        vec![
            Block::new(builtin::PARAGRAPH),
            Block::new(builtin::PARAGRAPH),
            Block::new("list_item"),
            Block::new(builtin::PARAGRAPH),
        ]
    );
    check_cache(&d);
}

#[cfg(feature = "automerge")]
#[test]
fn retyping_a_marker_keeps_the_keys_its_writer_put_on_it() {
    if !testing::skip_unless_store("automerge") {
        return;
    }
    let mut d = Document::load(&foreign_document()).unwrap();
    d.set_block_type(1, BlockType::Heading { level: 2 })
        .unwrap();
    assert_eq!(
        d.block(1).unwrap().block,
        Block::from(&BlockType::Heading { level: 2 })
    );
    check_cache(&d);
    let keys = marker_keys(&d.save().unwrap(), 1);
    assert_eq!(
        keys.get("kind").map(String::as_str),
        Some(format!("{:?}", proseframe::store::Value::from("warning")).as_str()),
        "the writer's own key was deleted: {keys:?}"
    );

    d.undo().unwrap();
    assert_eq!(d.block(1).unwrap().block, Block::new(builtin::PARAGRAPH));
    let keys = marker_keys(&d.save().unwrap(), 1);
    assert!(keys.contains_key("kind"), "{keys:?}");
    check_cache(&d);

    d.insert(2, "!").unwrap();
    assert!(marker_keys(&d.save().unwrap(), 1).contains_key("kind"));
}

#[test]
fn concurrent_attribute_edits_merge_key_by_key() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = doc_with("x");
    a.set_block_type(0, BlockType::Heading { level: 1 })
        .unwrap();
    let mut b = a.fork().unwrap();
    a.set_block_type(0, BlockType::Heading { level: 2 })
        .unwrap();
    b.set_block_type(0, BlockType::Heading { level: 3 })
        .unwrap();
    common::sync(&mut a, &mut b);
    let level = a.block(0).unwrap().block.int_attr("level");
    assert!(level == Some(2) || level == Some(3));
    assert_eq!(a.block(0).unwrap().block, b.block(0).unwrap().block);
    check_cache(&a);
    check_cache(&b);
    b.set_block_type(0, BlockType::Blockquote).unwrap();
    a.merge(&mut b).unwrap();
    assert_eq!(
        a.block(0).unwrap().block,
        Block::from(&BlockType::Blockquote)
    );
    assert_eq!(
        a.block(0).unwrap().block.parents,
        vec![builtin::BLOCKQUOTE.to_owned()]
    );
    check_cache(&a);
    let change = a.take_changes().pop().unwrap();
    assert_eq!(change.blocks, proseframe::model::Range::new(0, 1));
}

#[test]
fn instance_of_reads_every_instanced_family_and_its_kind() {
    let mut schema = Schema::builtin();
    schema
        .add_mark(MarkSpec::flag("citation").atomic())
        .unwrap();
    schema
        .add_mark(MarkSpec::flag("comment").annotated())
        .unwrap();

    assert_eq!(
        Vec::from_iter(schema.instanced_marks().map(|spec| spec.name.as_str())),
        ["citation", "comment"]
    );
    assert_eq!(
        schema.instance_of("citation:abc"),
        Some(("citation", "abc", InstanceKind::Atomic))
    );
    assert_eq!(
        schema.instance_of("comment:abc"),
        Some(("comment", "abc", InstanceKind::Range))
    );
    assert_eq!(schema.instance_of("code:abc"), None);
    assert_eq!(schema.instance_of("bold"), None);
    assert_eq!(schema.instance_of("mention:abc"), None);

    assert_eq!(
        schema.atomic_instance("citation:abc"),
        Some(("citation", "abc"))
    );
    assert_eq!(schema.atomic_instance("comment:abc"), None);

    assert!(schema.annotation_mark("comment").is_some());
    assert!(schema.annotation_mark("code").is_none());
    assert!(
        schema.annotation_mark("citation").is_none(),
        "an atom is not an annotation"
    );
    assert!(schema.atomic_mark("comment").is_none());
}

#[test]
fn an_app_declares_its_own_code_annotation_family() {
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("code").annotated()).unwrap();
    assert!(schema.mark("code").is_some(), "the formatting mark stays");
    assert!(schema.annotation_mark("code").is_some());

    let mut d = testing::fresh_with_schema(schema.clone());
    d.insert(1, "hello world").unwrap();
    let id = d
        .annotate(7..12, &Annotation::of_kind("code").with("label", "x"))
        .unwrap();
    d.set_mark(1..6, &Mark::flag(builtin::CODE), true).unwrap();
    assert_eq!(id.family(), "code");
    assert_eq!(d.annotation(&id).unwrap().range, Some((7..12).into()));
    assert_eq!(
        d.marks_at(2),
        [Mark::flag(builtin::CODE)].into_iter().collect()
    );
    check_cache(&d);

    if !testing::skip_unless_persist() {
        return;
    }
    let bytes = d.save().unwrap();
    let plain = testing::reload(&bytes, Schema::builtin()).unwrap();
    assert!(plain.annotations().is_empty(), "{:?}", plain.annotations());
    assert!(
        plain.spans().iter().all(|span| match span {
            Span::Text(run) => run.instances.is_empty(),
            Span::Block(_) => true,
        }),
        "{:?}",
        plain.spans()
    );
    assert_eq!(plain.expansion_for(&id.stored_name()), Expansion::None);
    let mut overridden = testing::reload(&bytes, Schema::builtin()).unwrap();
    overridden.configure_expansion(&id.stored_name(), Expansion::After);
    assert_eq!(
        overridden.expansion_for(&id.stored_name()),
        Expansion::After
    );
    let mut plain = plain;
    let again = testing::reload(&plain.save().unwrap(), schema).unwrap();
    assert_eq!(again.annotation(&id).unwrap().range, Some((7..12).into()));
}

#[test]
fn atomic_and_annotated_imply_instanced_and_no_expansion() {
    let atom = MarkSpec::flag("citation").atomic();
    assert!(atom.atomic && atom.instanced && !atom.annotated);
    assert_eq!(atom.expansion, Expansion::None);
    assert_eq!(atom.instance_kind(), Some(InstanceKind::Atomic));
    let spec = MarkSpec::flag("comment").annotated();
    assert!(spec.annotated && spec.instanced && !spec.atomic);
    assert_eq!(spec.expansion, Expansion::None);
    assert_eq!(spec.instance_kind(), Some(InstanceKind::Range));
    assert_eq!(MarkSpec::flag("bold").instance_kind(), None);
    assert_eq!(
        MarkSpec::flag("half").instanced().instance_kind(),
        None,
        "instanced alone is a naming convention, not something to make"
    );
    assert_eq!(
        MarkSpec::flag("citation").atomic().instance_kind(),
        Some(InstanceKind::Atomic)
    );
}

#[test]
fn schema_new_refuses_a_default_block_nothing_can_make() {
    assert_eq!(
        Schema::new(BlockSpec::text("")).err(),
        Some(SchemaError::InvalidName(String::new()))
    );
    assert_eq!(
        Schema::new(BlockSpec::container("box")).err(),
        Some(SchemaError::ContainerAsBlock("box".into()))
    );
    assert_eq!(
        Schema::new(BlockSpec::atom("rule")).err(),
        Some(SchemaError::NotADefaultBlock("rule".into()))
    );
    assert_eq!(
        Schema::new(BlockSpec::text("note").attr(AttrSpec::new("lang", AttrKind::Str))).err(),
        Some(SchemaError::NotADefaultBlock("note".into()))
    );
}

#[test]
fn a_default_block_with_a_defaulted_attribute_makes_well_formed_documents() {
    let schema = Schema::new(
        BlockSpec::text("note").attr(AttrSpec::new("lang", AttrKind::Str).with_default("en")),
    )
    .unwrap();
    let doc = testing::fresh_with_schema(schema);
    assert_eq!(doc.validate(), vec![]);
    let mut editor = proseframe::engine::Editor::with_document(
        doc,
        proseframe::engine::SurfaceConfig::rich_text(),
    );
    editor
        .execute(proseframe::engine::Command::InsertText("ab".into()))
        .unwrap();
    let enter = editor
        .execute(proseframe::engine::Command::SplitBlock)
        .unwrap();
    assert!(enter.is_applied());
    assert_eq!(editor.document().block_count(), 2);
    assert_eq!(editor.document().validate(), vec![]);
}

#[test]
fn a_mark_reads_back_without_an_attribute_that_holds_its_default() {
    let mut schema = Schema::builtin();
    schema
        .add_mark(MarkSpec::with_attr(
            "spoiler",
            AttrSpec::new("revealed", AttrKind::Bool).with_default(false),
        ))
        .unwrap();
    let flag = Mark::flag("spoiler");
    let spelled = Mark::with_attr("spoiler", "revealed", false);
    let revealed = Mark::with_attr("spoiler", "revealed", true);
    assert_eq!(schema.normalize_mark(&spelled), flag);
    assert_eq!(schema.normalize_mark(&revealed), revealed);

    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "secret other").unwrap();
    d.set_mark(1..7, &flag, true).unwrap();
    assert!(d.marks_at(2).contains(&flag), "{:?}", d.marks_at(2));
    d.set_mark(8..13, &spelled, true).unwrap();
    assert!(d.marks_at(9).contains(&flag), "{:?}", d.marks_at(9));
    d.set_mark(8..13, &revealed, true).unwrap();
    assert!(d.marks_at(9).contains(&revealed), "{:?}", d.marks_at(9));
    check_cache(&d);

    let mut editor = proseframe::engine::Editor::with_document(
        d,
        proseframe::engine::SurfaceConfig::rich_text(),
    );
    editor
        .set_selection(proseframe::engine::Selection::new(1, 7))
        .unwrap();
    assert!(editor.is_mark_active(&spelled));
    editor
        .execute(proseframe::engine::Command::ToggleFormat(spelled))
        .unwrap();
    assert!(
        editor
            .document()
            .marks_at(2)
            .iter()
            .all(|m| m.name != "spoiler"),
        "{:?}",
        editor.document().marks_at(2)
    );
}

#[test]
fn an_instanced_container_is_named_with_its_id_and_its_spec_must_hang_together() {
    let mut schema = Schema::builtin();
    schema
        .add_block(
            BlockSpec::container("aside")
                .instanced()
                .attr(AttrSpec::new("source", AttrKind::Str)),
        )
        .unwrap();
    let p = |parents: &[&str]| Block::new(builtin::PARAGRAPH).with_parents(parents.iter().copied());
    assert_eq!(schema.parent_spec("aside:7f3c").unwrap().name, "aside");
    assert!(schema.parent_spec("blockquote:7f3c").is_none());
    for (entry, instance) in [
        ("aside:7f3c", Some(("aside", "7f3c"))),
        ("aside", None),
        ("aside:", None),
        ("blockquote:7f3c", None),
    ] {
        assert_eq!(schema.container_instance(entry), instance, "{entry}");
    }
    assert!(schema.validate_block(&p(&["aside:7f3c"])).is_ok());
    assert!(
        schema
            .validate_block(&p(&[builtin::BLOCKQUOTE, "aside:7f3c", "aside:1"]))
            .is_ok()
    );
    assert_eq!(
        schema.validate_block(&p(&["aside"])),
        Err(SchemaError::MissingInstanceId {
            block: builtin::PARAGRAPH.into(),
            parent: "aside".into()
        })
    );
    assert!(matches!(
        schema.validate_block(&p(&["blockquote:7f3c"])),
        Err(SchemaError::NotAParent { .. })
    ));
    let no_attrs = std::collections::BTreeMap::new();
    assert!(matches!(
        schema.validate_container_attrs("aside", &no_attrs, true),
        Err(SchemaError::MissingAttr { .. })
    ));
    assert!(
        schema
            .validate_container_attrs("aside", &no_attrs, false)
            .is_ok()
    );

    let id = proseframe::model::ContainerId::parse("aside:7f3c").unwrap();
    assert_eq!(
        (id.name(), id.id(), id.entry()),
        ("aside", "7f3c", "aside:7f3c".into())
    );
    assert_ne!(
        proseframe::model::ContainerId::new("aside"),
        proseframe::model::ContainerId::new("aside")
    );

    for spec in [
        BlockSpec::text("callout").instanced(),
        BlockSpec::container("panel").attr(AttrSpec::new("tone", AttrKind::Str)),
        BlockSpec::container("grid").table().instanced(),
        BlockSpec::container("a:b").instanced(),
    ] {
        assert!(matches!(
            Schema::builtin().add_block(spec),
            Err(SchemaError::InvalidSpec { .. } | SchemaError::InvalidName(_))
        ));
    }
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("note").annotated()).unwrap();
    assert!(matches!(
        schema.add_block(BlockSpec::container("note").instanced()),
        Err(SchemaError::InvalidSpec { .. })
    ));
    let mut schema = Schema::builtin();
    schema
        .add_block(BlockSpec::container("note").instanced())
        .unwrap();
    assert!(matches!(
        schema.add_mark(MarkSpec::flag("note").annotated()),
        Err(SchemaError::InvalidSpec { .. })
    ));
    assert!(BlockSpec::container("x").instanced().selectable);
    assert!(
        !BlockSpec::container("x")
            .instanced()
            .selectable(false)
            .selectable
    );
    assert!(!BlockSpec::container("x").selectable);
}
