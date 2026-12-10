use crate::support::schema_with_annotations;
use std::rc::Rc;

use proseframe::engine::AtomElement;
use proseframe::model::{FragmentAtom, Payload};

struct Citations;

impl proseframe::engine::InstanceCodec for Citations {
    fn claims(&self, tag: &str, attrs: &[(String, String)]) -> bool {
        tag == "mark" && attrs.iter().any(|(k, v)| k == "class" && v == "note")
    }
    fn parse_html(
        &self,
        _tag: &str,
        _attrs: &[(String, String)],
        text: &str,
    ) -> Option<FragmentAtom> {
        Some(FragmentAtom::new(
            "citation",
            Payload::new().with("text", text),
        ))
    }
    fn to_html(&self, _atom: &FragmentAtom) -> Option<AtomElement> {
        None
    }
}

#[test]
fn a_codec_for_a_family_the_schema_does_not_declare_keeps_the_markup() {
    let mut codecs = proseframe::engine::AtomCodecs::none();
    codecs.set("citation", Rc::new(Citations));
    let (blocks, annotations, _) = proseframe::engine::html::from_html_fragment(
        "<p><mark class=\"note\">no title <strong>here</strong> at all</mark></p>",
        &schema_with_annotations(&["comment"]),
        &codecs,
    );

    assert!(annotations.is_empty(), "{annotations:?}");
    assert_eq!(blocks.len(), 1, "{blocks:?}");
    assert!(
        blocks[0].runs.iter().all(|run| run.atom.is_none()),
        "no atom was made, so nothing should have been swallowed: {blocks:?}"
    );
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
