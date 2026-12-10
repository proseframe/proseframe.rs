use std::collections::BTreeSet;
use std::fmt;
use std::rc::Rc;

use crate::document::plugin::{Keyed, model_error};
use crate::document::{Edit, Error, Plugin, PluginKey, Profile};
use crate::engine::drawn::DrawnText;
use crate::engine::hidden::HiddenText;
use crate::engine::html::InstanceCodec;
use crate::engine::input_rules::{InputRule, InputRules};
use crate::engine::plugin::Hooks;
use crate::engine::{
    Command, CommandArgs, CommandSpec, CommandStep, CustomCommand, Editor, Keystroke, Platform,
    SurfaceConfig,
};
use crate::model::{BlockSpec, MarkSpec, Schema, SchemaError};
use crate::view::extension::BlockParts;
use crate::view::inline::InlineNodeView;
use crate::view::{BlockRenderer, Extension, InlineRenderer, Look, TextColors};

pub(crate) type FeatureCommand = dyn Fn(&mut Edit<'_>, &CommandArgs) -> Result<CommandStep, Error>;

type MakePlugin = Rc<dyn Fn() -> Box<dyn Hooks>>;
type MakeExtension = Rc<dyn Fn() -> Box<dyn Extension>>;

/// One idea an editor can do, as one value: its blocks and marks, how each
/// mark looks, its commands, keys and typing rules, its plugin, its hidden
/// and drawn text, its atom codecs and what every view of the document
/// draws it with.
///
/// An application lists its features once, in a [`Kit`], and the kit
/// makes the [`Profile`] documents are created and opened under. So a
/// comment kind is named once, and is in the schema, allowed on the
/// surface and drawn by the view all together.
/// [`crate::Document::remove_feature`] takes all of it off again;
/// [`crate::Document::add_feature`] puts one on later.
///
/// A feature can be on many documents at once. What each document needs a
/// copy of, its plugin and each view's extension, the feature makes from
/// the function it is given, once per document and once per view.
///
/// ```
/// use proseframe::document::{Feature, Initial, Kit, Memory, Session};
/// use proseframe::engine::{Command, input_rules::InputRule};
/// use proseframe::model::{Mark, MarkSpec};
/// use proseframe::view::Look;
/// use proseframe::Document;
///
/// let highlight = Feature::new("highlight")
///     .mark(MarkSpec::flag("highlight"), Look::plain())
///     .key("mod-shift-h", Command::ToggleFormat(Mark::flag("highlight")))
///     .input_rule(InputRule::mark("highlight", "==", Mark::flag("highlight")));
/// let kit = Kit::rich_text().with(highlight)?;
/// let doc = Document::create(Memory, kit.profile("notes"), Session::new("p-17"), Initial::new())?;
/// assert_eq!(doc.features()?, ["highlight"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct Feature {
    name: String,
    blocks: Vec<BlockSpec>,
    marks: Vec<(MarkSpec, Look)>,
    codecs: Vec<(String, Rc<dyn InstanceCodec>)>,
    commands: Vec<(CommandSpec, Rc<FeatureCommand>)>,
    engine_commands: Vec<(CommandSpec, Rc<CustomCommand>)>,
    keys: Vec<(String, Command)>,
    input_rules: Vec<InputRule>,
    plugins: Vec<(&'static str, MakePlugin)>,
    hidden: Option<Rc<dyn HiddenText>>,
    drawn: Option<Rc<dyn DrawnText>>,
    extensions: Vec<MakeExtension>,
    block_renderers: Vec<(String, Rc<dyn BlockRenderer>)>,
    inline_renderers: Vec<(String, Rc<dyn InlineRenderer>)>,
    inline_views: Vec<(String, Rc<dyn InlineNodeView>)>,
    text_colors: Vec<(String, Rc<dyn TextColors>)>,
    block_parts: Vec<(String, Rc<dyn BlockParts>)>,
}

impl fmt::Debug for Feature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Feature")
            .field("name", &self.name)
            .field(
                "blocks",
                &self.blocks.iter().map(|b| &b.name).collect::<Vec<_>>(),
            )
            .field(
                "marks",
                &self.marks.iter().map(|(m, _)| &m.name).collect::<Vec<_>>(),
            )
            .field(
                "commands",
                &self
                    .commands
                    .iter()
                    .map(|(c, _)| c.name())
                    .collect::<Vec<_>>(),
            )
            .field(
                "plugins",
                &self.plugins.iter().map(|(n, _)| n).collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

impl Feature {
    /// An empty feature named `name`. The name is unique in a kit, and is
    /// what [`crate::Document::remove_feature`] takes.
    pub fn new(name: impl Into<String>) -> Feature {
        Feature {
            name: name.into(),
            blocks: Vec::new(),
            marks: Vec::new(),
            codecs: Vec::new(),
            commands: Vec::new(),
            engine_commands: Vec::new(),
            keys: Vec::new(),
            input_rules: Vec::new(),
            plugins: Vec::new(),
            hidden: None,
            drawn: None,
            extensions: Vec::new(),
            block_renderers: Vec::new(),
            inline_renderers: Vec::new(),
            inline_views: Vec::new(),
            text_colors: Vec::new(),
            block_parts: Vec::new(),
        }
    }

    /// The feature's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// A block type: in the kit's schema, and allowed on the surface of
    /// every document the feature is on.
    #[must_use]
    pub fn block(mut self, spec: BlockSpec) -> Feature {
        self.blocks.push(spec);
        self
    }

    /// A mark, and how it looks. An annotation family
    /// ([`MarkSpec::annotation`]) is also allowed on the surface, and the
    /// view measures its rows for the feature's extension when its look
    /// is [`Look::painted`].
    #[must_use]
    pub fn mark(mut self, spec: MarkSpec, look: Look) -> Feature {
        self.marks.push((spec, look));
        self
    }

    /// A range annotation kind ([`MarkSpec::annotation`]), and how it
    /// looks: a comment, a suggestion.
    #[must_use]
    pub fn annotation(self, kind: impl Into<String>, look: Look) -> Feature {
        self.mark(MarkSpec::annotation(kind), look)
    }

    /// An inline atom family ([`MarkSpec::atom`]), drawn by `renderer`.
    #[must_use]
    pub fn atom(
        self,
        family: impl Into<String>,
        renderer: impl InlineRenderer + 'static,
    ) -> Feature {
        let family = family.into();
        self.mark(MarkSpec::atom(family.clone()), Look::plain())
            .inline_renderer(family, renderer)
    }

    /// The HTML codec of an atom family: how copy writes its atoms and
    /// paste reads them back ([`crate::engine::html::InstanceCodec`]).
    #[must_use]
    pub fn codec(
        mut self,
        family: impl Into<String>,
        codec: impl InstanceCodec + 'static,
    ) -> Feature {
        self.codecs.push((family.into(), Rc::new(codec)));
        self
    }

    /// A command, run as [`Command::Custom`] under the spec's name, with
    /// the spec's effect and decision. `run` writes through `edit`, inside
    /// the command's Undo entry; an error rolls the command back.
    #[must_use]
    pub fn command(
        mut self,
        spec: CommandSpec,
        run: impl Fn(&mut Edit<'_>, &CommandArgs) -> Result<CommandStep, Error> + 'static,
    ) -> Feature {
        self.commands.push((spec, Rc::new(run)));
        self
    }

    pub(crate) fn engine_command(
        mut self,
        spec: CommandSpec,
        run: impl Fn(&mut Editor, &CommandArgs) -> crate::model::Result<CommandStep> + 'static,
    ) -> Feature {
        self.engine_commands.push((spec, Rc::new(run)));
        self
    }

    /// Bind `keystroke` (`"mod-shift-h"`, as [`Keystroke::parse_for`]
    /// reads it for the surface's platform) to `command`. The feature's keys are a keymap layer of their
    /// own, named after the feature, over the keys beneath.
    #[must_use]
    pub fn key(mut self, keystroke: &str, command: Command) -> Feature {
        self.keys.push((keystroke.to_owned(), command));
        self
    }

    /// A typing rule, run after the rules already there.
    #[must_use]
    pub fn input_rule(mut self, rule: InputRule) -> Feature {
        self.input_rules.push(rule);
        self
    }

    /// A plugin, installed under `key`, in kit order. `make` makes a
    /// fresh one for each document the feature is on.
    #[must_use]
    pub fn plugin<P: Plugin>(
        mut self,
        key: &PluginKey<P>,
        make: impl Fn() -> P + 'static,
    ) -> Feature {
        let made: MakePlugin = Rc::new(move || Box::new(Keyed(make())) as Box<dyn Hooks>);
        self.plugins.push((key.name(), made));
        self
    }

    /// Hide what `provider` answers, registered under the feature's name
    /// ([`crate::engine::hidden`]). A second call replaces the first.
    #[must_use]
    pub fn hide(mut self, provider: impl HiddenText + 'static) -> Feature {
        self.hidden = Some(Rc::new(provider));
        self
    }

    /// Draw what `provider` answers, registered under the feature's name
    /// ([`crate::engine::drawn`]). A second call replaces the first.
    #[must_use]
    pub fn drawn(mut self, provider: impl DrawnText + 'static) -> Feature {
        self.drawn = Some(Rc::new(provider));
        self
    }

    /// An extension every view of the document has, after the extensions
    /// of the features before. `make` makes one for each view.
    #[must_use]
    pub fn extension<E: Extension>(mut self, make: impl Fn() -> E + 'static) -> Feature {
        self.extensions
            .push(Rc::new(move || Box::new(make()) as Box<dyn Extension>));
        self
    }

    /// Draw every block of the type `type_name` with `renderer`
    /// ([`crate::extension::layout::DocumentLayout::set_block_renderer`]). The type is
    /// in the kit's schema.
    #[must_use]
    pub fn block_renderer(
        mut self,
        type_name: impl Into<String>,
        renderer: impl BlockRenderer + 'static,
    ) -> Feature {
        self.block_renderers
            .push((type_name.into(), Rc::new(renderer)));
        self
    }

    /// Draw every atom of the family `family` with `renderer`
    /// ([`crate::extension::layout::DocumentLayout::set_inline_renderer`]). The family
    /// is in the kit's schema.
    #[must_use]
    pub fn inline_renderer(
        mut self,
        family: impl Into<String>,
        renderer: impl InlineRenderer + 'static,
    ) -> Feature {
        self.inline_renderers
            .push((family.into(), Rc::new(renderer)));
        self
    }

    /// Show every inline node of the type `type_name`, an inline
    /// container type or an atom family, through `view`
    /// ([`crate::extension::inline`]).
    #[must_use]
    pub fn inline_view(
        mut self,
        type_name: impl Into<String>,
        view: impl InlineNodeView + 'static,
    ) -> Feature {
        self.inline_views.push((type_name.into(), Rc::new(view)));
        self
    }

    /// Color ranges of text with `colors`, registered under `name`
    /// ([`crate::extension::layout::DocumentLayout::set_text_colors`]).
    #[must_use]
    pub fn text_colors(
        mut self,
        name: impl Into<String>,
        colors: impl TextColors + 'static,
    ) -> Feature {
        self.text_colors.push((name.into(), Rc::new(colors)));
        self
    }

    /// Draw blocks as the parts `parts` names, each a paragraph with room
    /// above it for a header, registered under `name`
    /// ([`crate::extension::layout::DocumentLayout::set_block_parts`]).
    #[must_use]
    pub fn block_parts(
        mut self,
        name: impl Into<String>,
        parts: impl BlockParts + 'static,
    ) -> Feature {
        self.block_parts.push((name.into(), Rc::new(parts)));
        self
    }

    fn claims(&self) -> Vec<(&'static str, String)> {
        let mut out = vec![("feature", self.name.clone())];
        out.extend(self.blocks.iter().map(|b| ("block", b.name.clone())));
        out.extend(self.marks.iter().map(|(m, _)| ("mark", m.name.clone())));
        out.extend(self.codecs.iter().map(|(f, _)| ("codec", f.clone())));
        out.extend(
            self.commands
                .iter()
                .map(|(c, _)| ("command", c.name().to_owned())),
        );
        out.extend(
            self.engine_commands
                .iter()
                .map(|(c, _)| ("command", c.name().to_owned())),
        );
        out.extend(
            self.input_rules
                .iter()
                .map(|r| ("rule", r.name().to_owned())),
        );
        out.extend(
            self.plugins
                .iter()
                .map(|(n, _)| ("plugin", (*n).to_owned())),
        );
        out.extend(
            self.block_renderers
                .iter()
                .map(|(n, _)| ("block renderer", n.clone())),
        );
        out.extend(
            self.inline_renderers
                .iter()
                .map(|(n, _)| ("inline renderer", n.clone())),
        );
        out.extend(
            self.inline_views
                .iter()
                .map(|(n, _)| ("inline view", n.clone())),
        );
        out.extend(
            self.text_colors
                .iter()
                .map(|(n, _)| ("text colors", n.clone())),
        );
        out.extend(
            self.block_parts
                .iter()
                .map(|(n, _)| ("block parts", n.clone())),
        );
        out
    }

    fn keystrokes(&self, platform: Platform) -> impl Iterator<Item = (&str, Keystroke)> {
        self.keys.iter().filter_map(move |(k, _)| {
            Keystroke::parse_for(k, platform)
                .ok()
                .map(|parsed| (k.as_str(), parsed))
        })
    }

    fn check_against(
        &self,
        others: &[Rc<Feature>],
        platform: Platform,
    ) -> Result<(), FeatureError> {
        let theirs: BTreeSet<(&'static str, String)> =
            others.iter().flat_map(|f| f.claims()).collect();
        let taken = |name: String| FeatureError::NameTaken {
            feature: self.name.clone(),
            name,
        };
        let mut ours = BTreeSet::new();
        for claim in self.claims() {
            if theirs.contains(&claim) || !ours.insert(claim.clone()) {
                return Err(taken(claim.1));
            }
        }
        let their_keys: Vec<Keystroke> = others
            .iter()
            .flat_map(|f| f.keystrokes(platform).map(|(_, k)| k))
            .collect();
        let mut our_keys = Vec::new();
        for (text, key) in self.keystrokes(platform) {
            if their_keys.contains(&key) || our_keys.contains(&key) {
                return Err(taken(text.to_owned()));
            }
            our_keys.push(key);
        }
        Ok(())
    }

    fn check_parts(&self, schema: &Schema, platform: Platform) -> Result<(), FeatureError> {
        if self.extensions.is_empty()
            && let Some((spec, _)) = self.marks.iter().find(|(_, look)| look.is_painted())
        {
            return Err(FeatureError::PaintedByNothing {
                feature: self.name.clone(),
                name: spec.name.clone(),
            });
        }
        let unknown = |name: &str| FeatureError::RendererForUnknown {
            feature: self.name.clone(),
            name: name.to_owned(),
        };
        if let Some((name, _)) = self
            .block_renderers
            .iter()
            .find(|(name, _)| schema.block(name).is_none())
        {
            return Err(unknown(name));
        }
        if let Some((name, _)) = self
            .inline_renderers
            .iter()
            .find(|(name, _)| schema.atomic_mark(name).is_none())
        {
            return Err(unknown(name));
        }
        if let Some((name, _)) = self
            .inline_views
            .iter()
            .find(|(name, _)| schema.inline(name).is_none() && schema.atomic_mark(name).is_none())
        {
            return Err(unknown(name));
        }
        if let Some((key, _)) = self
            .keys
            .iter()
            .find(|(k, _)| Keystroke::parse_for(k, platform).is_err())
        {
            return Err(FeatureError::Key {
                feature: self.name.clone(),
                key: key.clone(),
            });
        }
        Ok(())
    }

    fn missing_from(&self, schema: &Schema) -> Vec<String> {
        let blocks = self
            .blocks
            .iter()
            .filter(|b| schema.block(&b.name).is_none())
            .map(|b| b.name.clone());
        let marks = self
            .marks
            .iter()
            .filter(|(m, _)| {
                schema.mark(&m.name).is_none() && schema.instanced_mark(&m.name).is_none()
            })
            .map(|(m, _)| m.name.clone());
        blocks.chain(marks).collect()
    }

    fn annotation_kinds(&self) -> impl Iterator<Item = &MarkSpec> {
        self.marks
            .iter()
            .map(|(spec, _)| spec)
            .filter(|spec| spec.annotated)
    }

    pub(crate) fn view_parts(&self) -> ViewParts<'_> {
        ViewParts { feature: self }
    }
}

pub(crate) struct ViewParts<'a> {
    feature: &'a Feature,
}

impl<'a> ViewParts<'a> {
    pub(crate) fn extensions(&self) -> impl Iterator<Item = Box<dyn Extension>> + 'a {
        self.feature.extensions.iter().map(|make| make())
    }

    pub(crate) fn block_renderers(&self) -> &'a [(String, Rc<dyn BlockRenderer>)] {
        &self.feature.block_renderers
    }

    pub(crate) fn inline_renderers(&self) -> &'a [(String, Rc<dyn InlineRenderer>)] {
        &self.feature.inline_renderers
    }

    pub(crate) fn inline_views(&self) -> &'a [(String, Rc<dyn InlineNodeView>)] {
        &self.feature.inline_views
    }

    pub(crate) fn text_colors(&self) -> &'a [(String, Rc<dyn TextColors>)] {
        &self.feature.text_colors
    }

    pub(crate) fn block_parts(&self) -> &'a [(String, Rc<dyn BlockParts>)] {
        &self.feature.block_parts
    }

    pub(crate) fn mark_looks(&self) -> impl Iterator<Item = (&'a str, &'a Look)> + 'a {
        self.feature
            .marks
            .iter()
            .filter(|(spec, look)| !spec.annotated && !look.is_plain())
            .map(|(spec, look)| (spec.name.as_str(), look))
    }

    pub(crate) fn annotation_looks(&self) -> impl Iterator<Item = (&'a str, &'a Look)> + 'a {
        self.feature
            .marks
            .iter()
            .filter(|(spec, look)| spec.annotated && look.draws())
            .map(|(spec, look)| (spec.name.as_str(), look))
    }

    pub(crate) fn drawn_annotations(&self) -> impl Iterator<Item = &'a str> + 'a {
        self.feature
            .marks
            .iter()
            .filter(|(spec, look)| spec.annotated && !look.is_plain())
            .map(|(spec, _)| spec.name.as_str())
    }
}

/// Why a [`Kit`] or a document refused a feature.
#[derive(Debug)]
#[non_exhaustive]
pub enum FeatureError {
    /// Another feature, the schema or the editor already has this name:
    /// a feature, a block, a mark, a command, a key, a typing rule, a
    /// plugin, a codec or a renderer's type.
    NameTaken {
        /// The feature refused.
        feature: String,
        /// The name it shares.
        name: String,
    },
    /// A mark or annotation kind is [`Look::painted`] and the feature has
    /// no extension to paint it.
    PaintedByNothing {
        /// The feature refused.
        feature: String,
        /// The mark or kind.
        name: String,
    },
    /// A renderer or inline view is for a block type or atom family the
    /// schema does not declare.
    RendererForUnknown {
        /// The feature refused.
        feature: String,
        /// The type or family.
        name: String,
    },
    /// The document's schema lacks the feature's blocks or marks
    /// ([`crate::Document::add_feature`]): a schema is fixed when a
    /// document opens.
    NotInSchema {
        /// The feature refused.
        feature: String,
        /// What is missing.
        missing: Vec<String>,
    },
    /// The schema refused one of the feature's blocks or marks.
    Schema {
        /// The feature refused.
        feature: String,
        /// The schema's reason.
        error: SchemaError,
    },
    /// A key is not a keystroke [`Keystroke::parse_for`] reads.
    Key {
        /// The feature refused.
        feature: String,
        /// The key as given.
        key: String,
    },
}

impl fmt::Display for FeatureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FeatureError::NameTaken { feature, name } => {
                write!(f, "feature {feature}: the name {name} is taken")
            }
            FeatureError::PaintedByNothing { feature, name } => {
                write!(
                    f,
                    "feature {feature}: {name} is painted, and the feature has no extension"
                )
            }
            FeatureError::RendererForUnknown { feature, name } => {
                write!(
                    f,
                    "feature {feature}: a renderer for {name}, which the schema does not declare"
                )
            }
            FeatureError::NotInSchema { feature, missing } => {
                write!(
                    f,
                    "feature {feature}: the schema lacks {}",
                    missing.join(", ")
                )
            }
            FeatureError::Schema { feature, error } => write!(f, "feature {feature}: {error}"),
            FeatureError::Key { feature, key } => {
                write!(f, "feature {feature}: {key} is not a keystroke")
            }
        }
    }
}

impl std::error::Error for FeatureError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            FeatureError::Schema { error, .. } => Some(error),
            _ => None,
        }
    }
}

/// An application's features, listed once: the kit makes the schema and
/// the [`Profile`] its documents are created and opened under
/// ([`Kit::profile`]), and every view of those documents picks up the
/// features' view parts when it mounts.
///
/// [`Kit::with`] refuses a mistake before any document exists: two
/// features that share a name, a block, a mark, a command, a key, a typing
/// rule, a plugin or a renderer's type; a [`Look::painted`] in a feature
/// with no extension; a renderer for a type the schema does not declare.
///
/// ```
/// use proseframe::document::{Feature, FeatureError, Kit};
/// use proseframe::view::Look;
///
/// let comments = Feature::new("comments").annotation("comment", Look::painted());
/// assert!(matches!(
///     Kit::rich_text().with(comments),
///     Err(FeatureError::PaintedByNothing { .. }),
/// ));
/// ```
#[derive(Clone, Debug)]
pub struct Kit {
    schema: Schema,
    surface: SurfaceConfig,
    features: Vec<Rc<Feature>>,
}

impl Kit {
    /// A kit over `schema` and `surface`, with no features yet.
    pub fn new(schema: Schema, surface: SurfaceConfig) -> Kit {
        Kit {
            schema,
            surface,
            features: Vec::new(),
        }
    }

    /// The built-in schema with everything on ([`SurfaceConfig::rich_text`]).
    pub fn rich_text() -> Kit {
        Kit::new(Schema::builtin(), SurfaceConfig::rich_text())
    }

    /// This kit, with its surface narrowed by `narrow`: tables off, a
    /// block not creatable. The features' blocks and annotation kinds are
    /// allowed on top of it.
    #[must_use]
    pub fn surface(mut self, narrow: impl FnOnce(&mut SurfaceConfig)) -> Kit {
        narrow(&mut self.surface);
        self
    }

    /// This kit, with `feature` after the features already in it.
    ///
    /// # Errors
    ///
    /// [`FeatureError::NameTaken`], [`FeatureError::PaintedByNothing`],
    /// [`FeatureError::RendererForUnknown`], [`FeatureError::Schema`] and
    /// [`FeatureError::Key`]; the kit is unchanged.
    pub fn with(mut self, feature: impl Into<Feature>) -> Result<Kit, FeatureError> {
        let feature = feature.into();
        let platform = self.surface.keymap.platform();
        feature.check_against(&self.features, platform)?;
        let mut schema = self.schema.clone();
        let refused = |error: SchemaError| match error {
            SchemaError::DuplicateBlock(name) | SchemaError::DuplicateMark(name) => {
                FeatureError::NameTaken {
                    feature: feature.name.clone(),
                    name,
                }
            }
            error => FeatureError::Schema {
                feature: feature.name.clone(),
                error,
            },
        };
        for block in &feature.blocks {
            schema.add_block(block.clone()).map_err(refused)?;
        }
        for (mark, _) in &feature.marks {
            schema.add_mark(mark.clone()).map_err(refused)?;
        }
        feature.check_parts(&schema, platform)?;
        let defaults = InputRules::defaults();
        if let Some(rule) = feature
            .input_rules
            .iter()
            .find(|rule| defaults.names().contains(&rule.name()))
        {
            return Err(FeatureError::NameTaken {
                feature: feature.name.clone(),
                name: rule.name().to_owned(),
            });
        }
        self.schema = schema;
        self.features.push(Rc::new(feature));
        Ok(self)
    }

    /// The schema: the kit's own, with every feature's blocks and marks.
    pub fn schema(&self) -> &Schema {
        &self.schema
    }

    /// The features' names, in kit order.
    pub fn features(&self) -> Vec<&str> {
        self.features.iter().map(|f| f.name()).collect()
    }

    /// The profile documents of this kit are created and opened under,
    /// which the application names `format`: the kit's schema and surface,
    /// and every feature, put on each document in kit order.
    pub fn profile(&self, format: impl Into<String>) -> Profile {
        Profile::new(format, self.schema.clone(), self.surface.clone())
            .with_features(self.features.clone())
    }
}

pub(crate) struct Placed {
    pub(crate) feature: Rc<Feature>,
    pub(crate) serial: u64,
    allowed_blocks: Vec<String>,
    allowed_kinds: Vec<String>,
    layer: bool,
    rules: Vec<String>,
    commands: Vec<String>,
    codecs: Vec<String>,
    hidden: bool,
    drawn: bool,
    plugins: Vec<&'static str>,
}

impl fmt::Debug for Placed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Placed")
            .field("feature", &self.feature.name)
            .field("serial", &self.serial)
            .finish_non_exhaustive()
    }
}

impl Placed {
    pub(crate) fn name(&self) -> &str {
        &self.feature.name
    }

    pub(crate) fn check_new(
        feature: &Feature,
        placed: &[Placed],
        editor: &Editor,
    ) -> Result<(), FeatureError> {
        let others: Vec<Rc<Feature>> = placed.iter().map(|p| p.feature.clone()).collect();
        Placed::check_among(feature, &others, editor)
    }

    fn check_among(
        feature: &Feature,
        others: &[Rc<Feature>],
        editor: &Editor,
    ) -> Result<(), FeatureError> {
        let platform = editor.config().keymap.platform();
        let schema = editor.document().schema();
        feature.check_against(others, platform)?;
        let missing = feature.missing_from(schema);
        if !missing.is_empty() {
            return Err(FeatureError::NotInSchema {
                feature: feature.name.clone(),
                missing,
            });
        }
        feature.check_parts(schema, platform)
    }

    pub(crate) fn place(
        editor: &mut Editor,
        feature: Rc<Feature>,
        serial: u64,
    ) -> Result<Placed, FeatureError> {
        let mut placed = Placed {
            feature: feature.clone(),
            serial,
            allowed_blocks: Vec::new(),
            allowed_kinds: Vec::new(),
            layer: false,
            rules: Vec::new(),
            commands: Vec::new(),
            codecs: Vec::new(),
            hidden: false,
            drawn: false,
            plugins: Vec::new(),
        };
        match placed.put_on(editor) {
            Ok(()) => Ok(placed),
            Err(e) => {
                placed.take_off(editor);
                Err(e)
            }
        }
    }

    fn put_on(&mut self, editor: &mut Editor) -> Result<(), FeatureError> {
        let feature = self.feature.clone();
        let taken = |name: &str| FeatureError::NameTaken {
            feature: feature.name.clone(),
            name: name.to_owned(),
        };
        let config = editor.config_mut();
        for block in &feature.blocks {
            if config.allowed_blocks.insert(block.name.clone()) {
                self.allowed_blocks.push(block.name.clone());
            }
        }
        for spec in feature.annotation_kinds() {
            if config.annotations.insert(spec.name.clone()) {
                self.allowed_kinds.push(spec.name.clone());
            }
        }
        if !feature.keys.is_empty() {
            let keymap = &mut config.keymap;
            let platform = keymap.platform();
            let mut bindings = Vec::new();
            for (key, command) in &feature.keys {
                let keystroke =
                    Keystroke::parse_for(key, platform).map_err(|_| FeatureError::Key {
                        feature: feature.name.clone(),
                        key: key.clone(),
                    })?;
                bindings.push((keystroke, command.clone()));
            }
            keymap.push_layer(feature.name.clone());
            self.layer = true;
            for (keystroke, command) in bindings {
                keymap.bind(keystroke, command);
            }
        }
        for rule in &feature.input_rules {
            if editor.input_rules().names().contains(&rule.name()) {
                return Err(taken(rule.name()));
            }
            editor.input_rules_mut().add(rule.clone());
            self.rules.push(rule.name().to_owned());
        }
        for (spec, run) in &feature.commands {
            let run = run.clone();
            editor
                .register(
                    spec.clone(),
                    move |editor: &mut Editor, args: &CommandArgs| {
                        run(&mut Edit::new(editor), args).map_err(model_error)
                    },
                )
                .map_err(|_| taken(spec.name()))?;
            self.commands.push(spec.name().to_owned());
        }
        for (spec, run) in &feature.engine_commands {
            let run = run.clone();
            editor
                .register(
                    spec.clone(),
                    move |editor: &mut Editor, args: &CommandArgs| run(editor, args),
                )
                .map_err(|_| taken(spec.name()))?;
            self.commands.push(spec.name().to_owned());
        }
        for (family, codec) in &feature.codecs {
            if editor.atom_codecs().get(family).is_some() {
                return Err(taken(family));
            }
            editor.register_atom_codec(family.clone(), codec.clone());
            self.codecs.push(family.clone());
        }
        if let Some(provider) = &feature.hidden {
            if let Some(before) = editor.set_hidden_text(feature.name.clone(), provider.clone()) {
                editor.set_hidden_text(feature.name.clone(), before);
                return Err(taken(&feature.name));
            }
            self.hidden = true;
        }
        if let Some(provider) = &feature.drawn {
            if let Some(before) = editor.set_drawn_text(feature.name.clone(), provider.clone()) {
                editor.set_drawn_text(feature.name.clone(), before);
                return Err(taken(&feature.name));
            }
            self.drawn = true;
        }
        for &(name, ref make) in &feature.plugins {
            editor
                .install_hooks(name, make())
                .map_err(|_| taken(name))?;
            self.plugins.push(name);
        }
        Ok(())
    }

    pub(crate) fn take_off(&self, editor: &mut Editor) {
        for name in &self.plugins {
            editor.take_hooks(name);
        }
        if self.drawn {
            editor.remove_drawn_text(self.name());
        }
        if self.hidden {
            editor.remove_hidden_text(self.name());
        }
        for family in &self.codecs {
            editor.unregister_atom_codec(family);
        }
        for name in &self.commands {
            editor.unregister_command(name);
        }
        for name in &self.rules {
            editor.input_rules_mut().remove(name);
        }
        let name = self.feature.name.clone();
        let config = editor.config_mut();
        if self.layer {
            config.keymap.remove_layer(&name);
        }
        for kind in &self.allowed_kinds {
            config.annotations.remove(kind);
        }
        for block in &self.allowed_blocks {
            config.allowed_blocks.remove(block);
        }
    }
}

#[cfg(any(test, feature = "internals"))]
impl crate::view::test_host::TestHost {
    /// Put `feature` on this host, as [`crate::Document::add_feature`]
    /// puts one on a document and a view picks it up: its blocks, kinds,
    /// keys, typing rules, commands, codecs, hidden and drawn text and
    /// plugins on the host's editor, and its extensions (after the ones
    /// already installed), renderers, inline views, text colors and looks
    /// on the host.
    ///
    /// # Errors
    ///
    /// What [`crate::Document::add_feature`] refuses: a name taken by
    /// another feature on the host or by the editor, blocks or marks the
    /// document's schema lacks, and the refusals of [`Kit::with`];
    /// nothing is put on.
    pub fn add_feature(&mut self, feature: impl Into<Feature>) -> Result<(), FeatureError> {
        let feature = Rc::new(feature.into());
        let others: Vec<Rc<Feature>> = self
            .features
            .iter()
            .filter_map(|added| added.clone().downcast::<Feature>().ok())
            .collect();
        Placed::check_among(&feature, &others, &self.editor)?;
        let serial = others.len() as u64 + 1;
        Placed::place(&mut self.editor, feature.clone(), serial)?;
        let (layout, core) = self.layout_and_front_end();
        super::mount::pick_up_feature(core, layout, serial, &feature);
        self.features.push(feature);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{Feature, Kit};
    use crate::document::testing::Chosen;
    use crate::document::{Document, Initial, Look, Session};
    use crate::engine::hidden::{HiddenKind, HiddenRange, HiddenText, HideMarks};
    use crate::engine::{Command, Selection};
    use crate::model::spans::{INSTANCES_READ, RUNS_READ};
    use crate::model::{Annotation, Fragment, Mark, MarkSpec, Range};

    struct Fillers {
        kinds: BTreeSet<String>,
    }

    impl HiddenText for Fillers {
        fn hidden(&self, doc: &crate::model::Document) -> Vec<HiddenRange> {
            doc.annotation_ranges_of(&self.kinds)
                .into_iter()
                .map(|(_, range)| HiddenRange::omitted(range))
                .collect()
        }
    }

    const PARAGRAPHS: usize = 20;

    fn twenty_paragraphs(kit: &Kit) -> Document<Chosen> {
        let content = Fragment::build(|f| {
            for _ in 0..PARAGRAPHS {
                f.paragraph().text("alpha beta gamma delta");
            }
        });
        let initial = Initial::new().content(content);
        Document::create(Chosen, kit.profile("notes"), Session::new("p-17"), initial).unwrap()
    }

    fn starts(doc: &Document<Chosen>) -> Vec<usize> {
        let editor = doc.shared.editor.borrow();
        (0..PARAGRAPHS)
            .map(|i| editor.document().block(i).unwrap().range.start + 1)
            .collect()
    }

    fn type_in_the_middle_counting(doc: &Document<Chosen>) -> (usize, usize) {
        let _ = doc.shared.editor.borrow().hidden();
        let at = starts(doc)[PARAGRAPHS / 2] + 2;
        doc.shared
            .editor
            .borrow_mut()
            .set_selection(Selection::caret(at))
            .unwrap();
        INSTANCES_READ.with(|n| n.set(0));
        RUNS_READ.with(|n| n.set(0));
        assert!(
            doc.execute(Command::InsertText("x".into()))
                .unwrap()
                .is_applied()
        );
        assert!(!doc.shared.editor.borrow().hidden().is_empty());
        (
            INSTANCES_READ.with(|n| n.get()),
            RUNS_READ.with(|n| n.get()),
        )
    }

    fn runs_of_the_middle(doc: &Document<Chosen>) -> usize {
        let editor = doc.shared.editor.borrow();
        editor.document().block_runs(PARAGRAPHS / 2).unwrap().len()
    }

    #[test]
    fn an_outside_hider_reads_only_its_own_kinds_and_again_only_the_paragraph_typed_in() {
        let fillers = Fillers {
            kinds: ["filler".to_owned()].into(),
        };
        let kit = Kit::rich_text()
            .with(Feature::new("comments").annotation("comment", Look::plain()))
            .unwrap()
            .with(
                Feature::new("fillers")
                    .annotation("filler", Look::plain())
                    .hide(fillers),
            )
            .unwrap();
        let doc = twenty_paragraphs(&kit);
        for start in starts(&doc) {
            for (kind, from, to) in [
                ("comment", 0, 5),
                ("comment", 6, 10),
                ("filler", 11, 16),
                ("comment", 17, 22),
            ] {
                let annotate = Command::Annotate {
                    range: Some(Range::new(start + from, start + to)),
                    annotation: Annotation::of_kind(kind),
                };
                assert!(doc.execute(annotate).unwrap().is_applied());
            }
        }

        let (instances, runs) = type_in_the_middle_counting(&doc);
        assert_eq!(instances, PARAGRAPHS);
        assert_eq!(runs, runs_of_the_middle(&doc));
    }

    #[test]
    fn a_hider_by_mark_name_reads_again_only_the_paragraph_typed_in() {
        let kit = Kit::rich_text()
            .with(
                Feature::new("fillers")
                    .mark(MarkSpec::flag("filler"), Look::plain())
                    .hide(HideMarks::named(HiddenKind::Omitted, ["filler"])),
            )
            .unwrap();
        let doc = twenty_paragraphs(&kit);
        for start in starts(&doc) {
            let mut editor = doc.shared.editor.borrow_mut();
            let doc = editor.document_mut();
            doc.set_mark(start + 11..start + 16, &Mark::flag("filler"), true)
                .unwrap();
            doc.set_mark(start..start + 5, &Mark::flag("bold"), true)
                .unwrap();
        }

        let (_, runs) = type_in_the_middle_counting(&doc);
        assert_eq!(runs, runs_of_the_middle(&doc));
        let hidden = doc.shared.editor.borrow().hidden();
        assert_eq!(hidden.spans().len(), PARAGRAPHS);
    }
}
