# Add custom blocks and inline atoms

Add a custom block type and inline atom family, draw them, and test both without a window.

A block type is a name in the [schema](../concepts/schema.md#block-specs) with a spec that says how Enter and Backspace behave in it. An inline atom family is an atomic mark whose instances represent indivisible objects, such as mentions. The engine keeps an unknown block type editable as text without retyping it. Declare its spec to control its behavior, then register a renderer. The steps below build a `callout` block and a `mention` atom in a headless editor, then draw both into the test host.

## Declare the block

Add a text block spec to the built-in schema and open a document on it. Change the name to your own type.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
// src/callouts.rs
use proseframe::model::{Block, BlockSpec, Document, Schema};
let mut schema = Schema::builtin();
schema.add_block(BlockSpec::text("callout")).unwrap();
let mut document = Document::in_memory_with_schema(schema);
document.set_block_type(0, Block::new("callout")).unwrap();
assert_eq!(document.block(0).unwrap().block.type_name, "callout");
```

The callout accepts typing, continues on Enter and joins the previous block when you press Backspace at its start. A document on the Automerge store takes the same schema through `Document::with_schema`.

## Give it behavior

The switches on [`BlockSpec`](https://docs.rs/proseframe/latest/proseframe/model/struct.BlockSpec.html) decide what Enter, Backspace and the prefix input rules do inside the block. A surface creates a block type only when its configuration lists it, so a toolbar button that retypes a paragraph needs one more line. Imports omitted from here on.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# use proseframe::engine::{Command, Editor, Outcome, Rejection, SurfaceConfig};
# use proseframe::model::{Block, BlockSpec, Document, Enter, Schema};
# let mut schema = Schema::builtin();
// Enter after a callout starts a paragraph, not another callout.
schema.add_block(BlockSpec::text("callout").enter(Enter::Default)).unwrap();
# let document = Document::in_memory_with_schema(schema);
# let mut editor = Editor::with_document(document, SurfaceConfig::rich_text());
let retype = Command::SetBlockType(Block::new("callout"));
// Does not work: the surface lists the built-in types only.
let refused = editor.execute(retype.clone()).unwrap();
assert!(matches!(refused, Outcome::Rejected(Rejection::BlockTypeNotAllowed(_))));
// Works.
editor.config_mut().allowed_blocks.insert("callout".to_owned());
assert!(editor.execute(retype).unwrap().is_applied());
```

The command now runs, and Enter at the end of the callout makes a paragraph. Behavior the spec cannot express, such as refusing to split the block at all, goes in an [engine plugin](formatting-and-shortcuts.md#intercept-commands-with-a-plugin).

## Draw it

A [`BlockRenderer`](https://docs.rs/proseframe/latest/proseframe/view/extension/trait.BlockRenderer.html) is registered by the type's name and replaces the view's own decoration for that block. The view still shapes and paints the text, so clicks, selection and the accessibility tree keep working. This one paints a panel behind the text and keeps the view's height; change the color and the radius.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# #[cfg(feature = "testing")] {
# use proseframe::extension::{BlockInfo, BlockRenderer, Bundle, Painter};
# use proseframe::view::Rect;
# use proseframe::view::test_host::TestHost;
# use proseframe::view::theme::Color;
const PANEL: Color = Color::rgb(0xfff4d6);
struct Panel;
impl BlockRenderer for Panel {
    fn paint(&self, block: &BlockInfo<'_>, bounds: Rect, painter: &mut dyn Painter) {
        // The block's box reaches into the gap before the next block.
        let height = bounds.height - block.typography.block_gap;
        painter.fill_rect(Rect::new(bounds.x, bounds.y, bounds.width, height), 4.0, PANEL);
    }
}
# let mut schema = proseframe::model::Schema::builtin();
# schema.add_block(proseframe::model::BlockSpec::text("callout")).unwrap();
# let mut document = proseframe::model::Document::in_memory_with_schema(schema);
# document.set_block_type(0, proseframe::model::Block::new("callout")).unwrap();
# document.insert(1, "Bring a coat.").unwrap();
let mut host = TestHost::new(document);
host.install(Bundle::new().block_renderer("callout", Panel));
assert!(host.draw().iter().any(|drawn| drawn.fill() == Some(PANEL)));
# }
```

The frame now draws the panel before the glyphs. In a window, the same bundle goes to the front-end adapter's `install`, with a `configure` step that adds the type to `allowed_blocks`.

## Declare an atom family

An atom family is a mark spec made atomic. `atomic()` forces expansion to none, so text typed beside an atom never joins it. Call it last.

```rust
# use proseframe::model::{MarkSpec, Schema};
let mut schema = Schema::builtin();
schema.add_mark(MarkSpec::flag("mention").atomic()).unwrap();
```

## Insert and read atoms

An atom is one sentinel character, U+FFFC, with a payload in a side object. The `text` key of the payload is the fallback text: what the default chip shows, what a plain-text paste gets, and what the atom becomes when pasted into a surface that refuses atoms or a schema without the family.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# use proseframe::engine::{Command, Editor, Outcome, SurfaceConfig};
# use proseframe::model::{Document, MarkSpec, Payload, Schema};
# let mut schema = Schema::builtin();
# schema.add_mark(MarkSpec::flag("mention").atomic()).unwrap();
# let document = Document::in_memory_with_schema(schema);
# let mut editor = Editor::with_document(document, SurfaceConfig::rich_text());
editor.execute(Command::InsertText("Ask ".into())).unwrap();
let inserted = editor.execute(Command::InsertAtom {
    family: "mention".into(),
    meta: Payload::new().with("text", "@ada").with("user", "u-17"),
}).unwrap();
let Outcome::Applied(applied) = inserted else { panic!("the surface takes atoms") };
let id = applied.instance.unwrap();
assert_eq!(editor.document().atom(&id).unwrap().fallback_text(), "@ada");
assert_eq!(editor.document().block_text(0).unwrap(), "Ask \u{fffc}");
```

The document now holds one atom. `atoms_at` finds it by position, `remove_atom` takes it out, and a surface with `atoms` off returns `Rejection::AtomsDisabled`.

## Draw atoms

An [`InlineRenderer`](https://docs.rs/proseframe/latest/proseframe/view/extension/trait.InlineRenderer.html) is registered by family. It returns a width once per layout and paints into the sentinel's box on its row. This one measures its label with the text system that will draw it.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# #[cfg(feature = "testing")] {
# use proseframe::extension::{AtomInfo, Bundle, InlineRenderer, MeasureText, Painter};
# use proseframe::view::Rect;
# use proseframe::view::test_host::{Drawn, TestHost};
# use proseframe::view::theme::Color;
struct Pill;
impl InlineRenderer for Pill {
    fn measure(&self, atom: &AtomInfo<'_>, text: &dyn MeasureText) -> f32 {
        text.label_width(atom.text, &atom.typography.family, atom.style.font_size) + 8.0
    }
    fn paint(&self, atom: &AtomInfo<'_>, bounds: Rect, painter: &mut dyn Painter) {
        painter.fill_rect(bounds, bounds.height / 2.0, Color::rgb(0xdde8ff));
        let (family, size) = (&atom.typography.family, atom.style.font_size);
        painter.draw_label(bounds, atom.text, family, size, Color::rgb(0x1a3d8f));
    }
}
# let mut schema = proseframe::model::Schema::builtin();
# schema.add_mark(proseframe::model::MarkSpec::flag("mention").atomic()).unwrap();
# let mut document = proseframe::model::Document::in_memory_with_schema(schema);
# document.insert(1, "Ask ").unwrap();
# document.insert_atom(5, "mention", &proseframe::model::Payload::new().with("text", "@ada")).unwrap();
let mut host = TestHost::new(document);
host.install(Bundle::new().inline_renderer("mention", Pill));
let drawn = host.draw();
assert!(drawn.iter().any(|d| matches!(d, Drawn::Label { text, .. } if text == "@ada")));
# }
```

The frame now draws the pill where the chip was. The box is a whole number of no-break spaces wide, so it can be up to half a space wider than the width asked for.

## Copy and paste them as HTML

Without a codec an atom is copied as `<span data-atom>` with its payload, which round-trips between Proseframe editors. An [`InstanceCodec`](https://docs.rs/proseframe/latest/proseframe/engine/html/trait.InstanceCodec.html) registered for the family writes the element other applications expect and reads such elements back. A codec must parse the elements it writes. Otherwise, the atom returns as plain text on paste.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# use std::rc::Rc;
# use proseframe::engine::FragmentAtom;
# use proseframe::engine::html::{AtomElement, InstanceCodec};
# use proseframe::engine::{Editor, SurfaceConfig};
# use proseframe::model::{Document, Payload};
struct MentionLinks;
impl InstanceCodec for MentionLinks {
    fn to_html(&self, atom: &FragmentAtom) -> Option<AtomElement> {
        let user = atom.meta.str("user")?;
        Some(AtomElement::new("a").attr("href", format!("/people/{user}")).text(atom.fallback_text()))
    }
    fn claims(&self, tag: &str, attrs: &[(String, String)]) -> bool {
        tag == "a" && attrs.iter().any(|(key, value)| key == "href" && value.starts_with("/people/"))
    }
    fn parse_html(&self, _tag: &str, attrs: &[(String, String)], text: &str) -> Option<FragmentAtom> {
        let user = &attrs.iter().find(|(key, _)| key == "href")?.1["/people/".len()..];
        Some(FragmentAtom::new("mention", Payload::new().with("text", text).with("user", user)))
    }
}
# let mut editor = Editor::with_document(Document::in_memory(), SurfaceConfig::rich_text());
editor.register_atom_codec("mention", Rc::new(MentionLinks));
```

Copies now write a link per mention, and a pasted link under `/people/` becomes a mention again. The `text` key is what a plain-text paste receives, so keep it readable.

## Check it headless

Run both drawing samples on the [test host](annotations-extension.md#test-with-the-test-host). It uses a ten-pixel monospace shaper and records each drawing operation. Check that the panel appears before the glyphs, identified by `Drawn::is_text`, and that the mention appears as a pill. Rectangle coordinates correspond to character units.

## See also

- [Schema: blocks and marks](../concepts/schema.md#block-specs)
- [Inline atoms, block atoms and annotations](../concepts/atoms-and-annotations.md#inline-atoms)
- [The view and front-end adapters](../concepts/view-and-front-ends.md#view-extensions)
- [Draw comments with a view extension](annotations-extension.md)
- [Add a mark, a shortcut, an input rule and a command](formatting-and-shortcuts.md)
