use crate::egui::common;

use common::{Handle, article, context, engine, marks_document, model, table_document};
use proseframe::adapter::front_end::paint::Step;
use proseframe::adapter::front_end::shaper::{ShapedMarker, ShapedText};
use proseframe::egui::shaper::EguiShaper;
use proseframe::egui::{EditorWidget, fonts};
use proseframe::engine::{Command, SurfaceConfig};
use proseframe::extension::shaper::Shaper;
use proseframe::model::Document;
use proseframe::view::MonoShaper;
use proseframe::view::theme::Theme;
use proseframe::view::typography::Typography;

const SIZE: [f32; 2] = [900.0, 760.0];

fn frame(ctx: &egui::Context, widget: &mut EditorWidget, size: [f32; 2]) -> usize {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(size[0], size[1]),
        )),
        ..egui::RawInput::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        let rect = ui.max_rect();
        widget.show_in(ui, rect);
    });
    output.textures_delta.clear();
    let shapes = output.shapes.len();
    let _ = ctx.tessellate(output.shapes, ctx.pixels_per_point());
    shapes
}

fn mounted_over(ctx: &egui::Context, document: Document, theme: Theme) -> (Handle, EditorWidget) {
    let (doc, mut widget) = common::mounted(document, SurfaceConfig::rich_text(), ctx);
    widget.front_end_mut().set_theme(theme);
    (doc, widget)
}

fn widget_over(ctx: &egui::Context, document: Document, theme: Theme) -> EditorWidget {
    mounted_over(ctx, document, theme).1
}

fn widget_in(ctx: &egui::Context, document: Document, typography: Typography) -> EditorWidget {
    let (_, mut widget) = common::mounted(document, SurfaceConfig::rich_text(), ctx);
    widget.style_mut().set_typography(typography);
    widget
}

#[test]
fn the_widget_paints_every_fixture() {
    for theme in [Theme::light(), Theme::dark()] {
        for document in [marks_document(), table_document(), article()] {
            let ctx = context();
            let mut widget = widget_over(&ctx, document, theme);
            let mut last = 0;
            for _ in 0..3 {
                last = frame(&ctx, &mut widget, SIZE);
            }
            assert!(last > 0, "the widget drew nothing");
            let stats = widget.front_end().frame_state().stats();
            assert!(stats.blocks_painted > 0, "no block was exposed");
            assert!(stats.rows_painted > 0, "no row was exposed");
        }
    }
}

#[test]
fn a_widget_scrolled_before_its_first_pass_opens_there() {
    let ctx = context();
    let mut widget = widget_over(&ctx, article(), Theme::light());
    widget.front_end_mut().frame_state_mut().set_scroll_y(300.0);
    frame(&ctx, &mut widget, SIZE);
    assert_eq!(widget.front_end().frame_state().stats().frame, 1);
    assert_eq!(widget.front_end().frame_state().scroll_y(), 300.0);
}

#[test]
fn the_wheel_scrolls_within_the_document() {
    let ctx = context();
    let mut widget = widget_over(&ctx, article(), Theme::light());
    frame(&ctx, &mut widget, SIZE);
    assert_eq!(widget.front_end().frame_state().scroll_y(), 0.0);
    widget.front_end_mut().frame_state_mut().scroll_by(400.0);
    frame(&ctx, &mut widget, SIZE);
    assert!(
        widget.front_end().frame_state().scroll_y() > 0.0,
        "the document scrolled"
    );
    widget
        .front_end_mut()
        .frame_state_mut()
        .scroll_by(-10_000.0);
    assert_eq!(
        widget.front_end().frame_state().scroll_y(),
        0.0,
        "and is clamped at the top"
    );
    widget
        .front_end_mut()
        .frame_state_mut()
        .scroll_by(10_000_000.0);
    assert!(
        widget.front_end().frame_state().scroll_y()
            <= widget.front_end().frame_state().max_scroll(),
        "and at the bottom"
    );
}

#[test]
fn only_the_exposed_blocks_are_shaped() {
    let ctx = context();
    let document = article();
    let blocks = document.block_count();
    let mut widget = widget_over(&ctx, document, Theme::light());
    frame(&ctx, &mut widget, SIZE);
    let painted = widget.front_end().frame_state().stats().blocks_painted;
    assert!(painted > 0);
    assert!(
        painted < blocks,
        "every one of the {blocks} blocks was exposed; nothing was virtualized"
    );
}

#[test]
fn the_widget_adds_its_faces_beside_the_app_s_own() {
    let app = egui::FontFamily::Name("the application's own".into());
    let app_fonts = || {
        let mut definitions = egui::FontDefinitions::default();
        let hack = definitions.font_data["Hack"].clone();
        definitions
            .font_data
            .insert("the application's face".to_owned(), hack);
        definitions
            .families
            .insert(app.clone(), vec!["the application's face".to_owned()]);
        definitions
    };
    let ctx = egui::Context::default();
    ctx.set_fonts(app_fonts());
    let mut widget = widget_over(&ctx, article(), Theme::light());
    let ours = |ctx: &egui::Context| {
        ctx.fonts(|f| {
            f.definitions()
                .font_data
                .values()
                .filter(|data| is_ours(data))
                .count()
        })
    };

    frame(&ctx, &mut widget, SIZE);
    assert!(
        widget.front_end().frame_state().stats().blocks_painted > 0,
        "the first frame painted the page"
    );
    let families = ctx.fonts(|f| f.definitions().families.clone());
    assert!(
        families.contains_key(&app),
        "the application's family survived"
    );
    assert_eq!(ours(&ctx), fonts::FACES.len());
    let reading = &families[&egui::FontFamily::Name(fonts::READING.into())];
    assert_eq!(
        first_face(&ctx, fonts::READING),
        Some(fonts::FACES[0].1.to_vec()),
        "the reading face comes first"
    );
    assert!(
        reading.len() > 1,
        "and egui's bundled faces are behind it: {reading:?}"
    );

    frame(&ctx, &mut widget, SIZE);
    assert_eq!(ours(&ctx), fonts::FACES.len(), "added once");

    ctx.set_fonts(app_fonts());
    frame(&ctx, &mut widget, SIZE);
    frame(&ctx, &mut widget, SIZE);
    assert_eq!(ours(&ctx), fonts::FACES.len(), "and added again");
    assert!(ctx.fonts(|f| f.definitions().families.contains_key(&app)));
    assert!(widget.front_end().frame_state().stats().blocks_painted > 0);
}

fn is_ours(data: &egui::FontData) -> bool {
    fonts::FACES.iter().any(|(_, bytes)| *data.font == **bytes)
}

fn first_face(ctx: &egui::Context, family: &str) -> Option<Vec<u8>> {
    ctx.fonts(|f| {
        let definitions = f.definitions();
        let first = definitions
            .families
            .get(&egui::FontFamily::Name(family.into()))?
            .first()?;
        Some(definitions.font_data.get(first)?.font.to_vec())
    })
}

#[test]
fn an_app_font_named_like_a_face_does_not_replace_it() {
    let ctx = egui::Context::default();
    let mut definitions = egui::FontDefinitions::default();
    let hack = definitions.font_data["Hack"].clone();
    definitions
        .font_data
        .insert(fonts::READING.to_owned(), hack);
    definitions
        .families
        .get_mut(&egui::FontFamily::Proportional)
        .unwrap()
        .insert(0, fonts::READING.to_owned());
    ctx.set_fonts(definitions);
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.label("the application, before a document is open");
    });
    output.textures_delta.clear();
    let mut widget = widget_over(&ctx, article(), Theme::light());
    for _ in 0..3 {
        frame(&ctx, &mut widget, SIZE);
    }
    for (family, bytes) in fonts::FACES {
        assert_eq!(
            first_face(&ctx, family),
            Some(bytes.to_vec()),
            "{family} is not set in the crate's face"
        );
    }
    assert!(widget.front_end().frame_state().stats().blocks_painted > 0);
}

fn idle_repaint_delay(window_focused: bool) -> std::time::Duration {
    let ctx = context();
    let mut widget = widget_over(&ctx, article(), Theme::light());
    let mut delay = std::time::Duration::MAX;
    for i in 0..4 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(SIZE[0], SIZE[1]),
            )),
            time: Some(1.0 + f64::from(i)),
            focused: window_focused,
            ..egui::RawInput::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let rect = ui.max_rect();
            widget.show_in(ui, rect);
        });
        output.textures_delta.clear();
        delay = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map_or(std::time::Duration::MAX, |v| v.repaint_delay);
        let _ = ctx.tessellate(output.shapes, ctx.pixels_per_point());
    }
    delay
}

#[test]
fn a_window_in_the_background_is_not_woken_for_the_blink() {
    assert_eq!(idle_repaint_delay(false), std::time::Duration::MAX);
    assert!(idle_repaint_delay(true) < std::time::Duration::from_secs(2));
}

#[test]
fn an_atlas_rebuild_reshapes_the_page_rather_than_blanking_it() {
    let ctx = context();
    let mut widget = widget_over(&ctx, article(), Theme::light());
    frame(&ctx, &mut widget, SIZE);
    frame(&ctx, &mut widget, SIZE);

    let before = EguiShaper::new(ctx.clone(), fonts::typography()).generation();
    let painted = widget.front_end().frame_state().stats().blocks_painted;
    assert!(painted > 0, "the page had text on it to begin with");
    let invalidations = widget.layout().invalidations();

    rebuild_atlas(&ctx, "an-extra-family");
    frame(&ctx, &mut widget, SIZE);

    let after = EguiShaper::new(ctx.clone(), fonts::typography()).generation();
    assert_ne!(
        before, after,
        "the shaper has to say its earlier lines are worthless"
    );
    assert!(
        widget.layout().invalidations() > invalidations,
        "and the layout has to have dropped them"
    );
    assert_eq!(
        widget.front_end().frame_state().stats().blocks_painted,
        painted,
        "the same page, shaped again rather than left blank"
    );
}

fn rebuild_atlas(ctx: &egui::Context, extra: &str) {
    let mut definitions = ctx.fonts(|f| f.definitions().clone());
    let reading = egui::FontFamily::Name(fonts::READING.into());
    let chain = definitions.families[&reading].clone();
    definitions
        .families
        .insert(egui::FontFamily::Name(extra.into()), chain);
    ctx.set_fonts(definitions);
}

#[test]
fn the_shaper_generation_rises_with_every_atlas_rebuild_and_only_then() {
    let ctx = context();
    let mut widget = widget_over(&ctx, article(), Theme::light());
    let generation = || EguiShaper::new(ctx.clone(), fonts::typography()).generation();
    frame(&ctx, &mut widget, SIZE);
    frame(&ctx, &mut widget, SIZE);
    let mut last = generation();
    for k in 0..16 {
        frame(&ctx, &mut widget, SIZE);
        assert_eq!(generation(), last, "no rebuild, the same number");
        rebuild_atlas(&ctx, &format!("an-extra-family-{k}"));
        frame(&ctx, &mut widget, SIZE);
        let next = generation();
        assert!(next > last, "rebuild {k}: {next} after {last}");
        last = next;
    }
}

fn kind(step: &Step) -> &'static str {
    match step {
        Step::BeginLayer => "begin-layer",
        Step::EndLayer => "end-layer",
        Step::Quad(_) => "quad",
        Step::Polyline { .. } => "polyline",
        Step::Shadow { .. } => "shadow",
        Step::Caret(_) => "caret",
        Step::BlockRenderer { .. } => "block-renderer",
        Step::Marker { .. } => "marker",
        Step::Text { .. } => "text",
        Step::Atom { .. } => "atom",
        Step::Layer(_) => "layer",
        Step::Node { .. } => "node",
        Step::Inline { .. } => "inline",
        Step::Fade { .. } => "fade",
        Step::Clip { .. } => "clip",
        Step::Ellipsis(_) => "ellipsis",
    }
}

struct MonoDrawsNoRules(MonoShaper);

impl Shaper for MonoDrawsNoRules {
    fn glyph_detail(&self) -> proseframe::extension::shaper::GlyphDetail {
        self.0.glyph_detail()
    }

    fn shape(
        &self,
        request: &proseframe::adapter::front_end::shaper::ShapeRequest<'_>,
    ) -> ShapedText {
        self.0.shape(request)
    }

    fn shape_label(
        &self,
        text: &str,
        family: Option<&str>,
        font_size: f32,
        color: proseframe::view::theme::Color,
    ) -> ShapedMarker {
        self.0.shape_label(text, family, font_size, color)
    }

    fn draws_decorations(&self) -> bool {
        false
    }
}

#[test]
fn the_step_list_is_the_shaper_independent_one() {
    let tall = (900.0, 4000.0);
    let typography = || {
        let mut t = fonts::typography();
        t.body_size = 18.0;
        t.body_line_height = 31.5;
        t.code_size = 0.9;
        t.max_width = 832.0;
        t.padding = 40.0;
        t
    };
    let fixtures: [fn() -> Document; 2] = [marks_document, table_document];
    for fixture in fixtures {
        let ctx = context();
        let shaper = EguiShaper::new(ctx.clone(), typography());
        let mono = MonoDrawsNoRules(MonoShaper { advance: 10.0 });

        let mut theirs = widget_in(&ctx, fixture(), typography());
        let mono_steps: Vec<&'static str> =
            theirs.prepare(&mono, tall).steps.iter().map(kind).collect();

        let mut ours = widget_in(&ctx, fixture(), typography());
        let our_steps: Vec<&'static str> =
            ours.prepare(&shaper, tall).steps.iter().map(kind).collect();
        assert_eq!(
            our_steps, mono_steps,
            "egui's frame draws different things from the monospace shaper's"
        );
    }
}

#[test]
fn the_ink_lands_on_the_baseline_the_editor_computed() {
    let ctx = context();
    let mut widget = widget_over(&ctx, marks_document(), Theme::light());
    frame(&ctx, &mut widget, SIZE);

    let shaper = EguiShaper::new(ctx.clone(), fonts::typography());
    let prepared = widget.prepare(&shaper, (SIZE[0], SIZE[1]));
    let origin = widget.origin();
    let (_, block_origin, block) = prepared
        .blocks
        .iter()
        .find(|(_, _, l)| !l.text.is_empty())
        .expect("a block with text")
        .clone();
    let baseline = block.baseline_y(block_origin.1, 0) + origin.1;
    let (ascent, descent) = (block.ascent, block.descent);

    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(SIZE[0], SIZE[1]),
        )),
        ..egui::RawInput::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        let rect = ui.max_rect();
        widget.show_in(ui, rect);
    });
    output.textures_delta.clear();
    let mut checked = 0;
    for clipped in &output.shapes {
        let egui::Shape::Mesh(mesh) = &clipped.shape else {
            continue;
        };
        let top = mesh
            .vertices
            .iter()
            .map(|v| v.pos.y)
            .fold(f32::INFINITY, f32::min);
        let bottom = mesh
            .vertices
            .iter()
            .map(|v| v.pos.y)
            .fold(f32::NEG_INFINITY, f32::max);
        if bottom < baseline - ascent - 4.0 || top > baseline + descent + 4.0 {
            continue;
        }
        assert!(
            top >= baseline - ascent - 6.0 && bottom <= baseline + descent + 6.0,
            "a glyph mesh ({top}..{bottom}) left the row whose baseline is {baseline} \
             (ascent {ascent}, descent {descent})"
        );
        checked += 1;
    }
    assert!(checked > 0, "no glyph mesh was drawn on the first row");
}

#[test]
fn a_selection_and_a_composition_reach_the_screen() {
    let ctx = context();
    let (doc, mut widget) = mounted_over(&ctx, marks_document(), Theme::light());
    frame(&ctx, &mut widget, SIZE);
    let shaper = EguiShaper::new(ctx.clone(), fonts::typography());

    let prepared = widget.prepare(&shaper, (SIZE[0], SIZE[1]));
    assert!(prepared.decorations.caret.is_some(), "a caret is drawn");
    assert!(prepared.decorations.selection.is_empty());

    let start = model(&doc, |doc| {
        doc.block(1).expect("a second block").range.start
    }) + 1;
    select(&doc, start, start + 60);
    let prepared = widget.prepare(&shaper, (SIZE[0], SIZE[1]));
    assert!(
        !prepared.decorations.selection.is_empty(),
        "the selection covers rows"
    );
    assert!(prepared.decorations.caret.is_none(), "and hides the caret");
    let shapes = frame(&ctx, &mut widget, SIZE);
    assert!(shapes > 0);

    select(&doc, start + 12, start + 12);
    engine(&doc, |editor| {
        editor
            .begin_composition()
            .expect("a collapsed selection can start a composition");
        editor
            .update_composition("compositing", 11)
            .expect("marked text replaces the marked range");
    });
    let prepared = widget.prepare(&shaper, (SIZE[0], SIZE[1]));
    assert!(
        !prepared.decorations.composition.is_empty(),
        "the marked range is underlined"
    );
}

#[test]
fn a_cell_selection_reaches_the_screen() {
    let ctx = context();
    let (doc, mut widget) = mounted_over(&ctx, table_document(), Theme::light());
    frame(&ctx, &mut widget, SIZE);
    let shaper = EguiShaper::new(ctx.clone(), fonts::typography());

    let cell_start = |row: usize, col: usize| {
        model(&doc, |doc| {
            let id = doc.tables().first().expect("a table").clone();
            let index = doc
                .table(&id)
                .and_then(|map| map.cell_at(row, col)?.first_block())
                .expect("a stored cell");
            doc.block(index).expect("a block").range.start + 1
        })
    };
    let anchor = cell_start(1, 0);
    let head = cell_start(2, 1);
    doc.execute(Command::SelectCells { anchor, head })
        .expect("the cells are in one table");
    let prepared = widget.prepare(&shaper, (SIZE[0], SIZE[1]));
    assert!(
        prepared.decorations.cell_selection.is_some(),
        "the cell selection has a hull"
    );
    assert!(frame(&ctx, &mut widget, SIZE) > 0);
}

fn select(doc: &Handle, from: usize, to: usize) {
    doc.execute(Command::MoveTo {
        pos: from,
        extend: false,
    })
    .expect("a position in the document");
    if to != from {
        doc.execute(Command::MoveTo {
            pos: to,
            extend: true,
        })
        .expect("a position in the document");
    }
}

fn pass_at(
    ctx: &egui::Context,
    widget: &mut EditorWidget,
    events: Vec<egui::Event>,
    time: f64,
) -> std::time::Duration {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(SIZE[0], SIZE[1]),
        )),
        time: Some(time),
        events,
        ..egui::RawInput::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        let rect = ui.max_rect();
        widget.show_in(ui, rect);
    });
    output.textures_delta.clear();
    output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map_or(std::time::Duration::MAX, |v| v.repaint_delay)
}

#[test]
fn a_caret_that_does_not_blink_asks_for_no_frames_and_never_panics() {
    for interval in [std::time::Duration::ZERO, std::time::Duration::MAX] {
        let ctx = context();
        let mut typography = fonts::typography();
        typography.caret.blink_interval = interval;
        let (doc, mut widget) =
            common::mounted(Document::in_memory(), SurfaceConfig::rich_text(), &ctx);
        widget.style_mut().set_typography(typography);
        let mut delay = std::time::Duration::ZERO;
        for i in 0..6 {
            delay = pass_at(&ctx, &mut widget, Vec::new(), 1.0 + i as f64);
        }
        assert!(
            delay >= std::time::Duration::from_secs(1),
            "{interval:?}: an idle editor asked for a frame in {delay:?}"
        );
        for i in 0..5 {
            pass_at(
                &ctx,
                &mut widget,
                vec![egui::Event::Text("x".to_owned())],
                10.0 + i as f64 * 0.05,
            );
        }
        assert_eq!(
            model(&doc, |doc| doc.block_text(0)).as_deref(),
            Some("xxxxx")
        );
    }
}

#[test]
fn a_new_typography_reaches_the_layout_and_the_shaper() {
    let ctx = context();
    let mut widget = widget_over(&ctx, article(), Theme::light());
    frame(&ctx, &mut widget, SIZE);
    let mut typography = widget.layout().typography().clone();
    typography.body_size += 6.0;
    widget.style_mut().set_typography(typography.clone());
    assert_eq!(widget.layout().typography(), &typography);
    let shaper = widget.shaper_for(&ctx);
    assert_eq!(
        shaper.typography.body_size, typography.body_size,
        "the shaper is made from the layout's typography"
    );
    frame(&ctx, &mut widget, SIZE);
}

fn click_at(at: egui::Pos2) -> Vec<egui::Event> {
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    vec![egui::Event::PointerMoved(at), button(true), button(false)]
}

#[test]
fn the_wheel_scrolls_the_page_and_a_click_lands_on_the_page_as_scrolled() {
    let mut driver = common::Driver::new(article());
    let over = egui::pos2(300.0, 300.0);
    driver.pass(click_at(over));
    let unscrolled = driver.engine(|editor| editor.selection().head());
    driver.pass(vec![
        egui::Event::PointerMoved(over),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -240.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
        },
    ]);
    for _ in 0..30 {
        driver.pass(Vec::new());
    }
    assert!(
        driver.widget.front_end().frame_state().scroll_y() > 0.0,
        "the page moved"
    );
    driver.pass(click_at(over));
    let scrolled = driver.engine(|editor| editor.selection().head());
    assert!(
        scrolled > unscrolled,
        "{scrolled} is further down than {unscrolled}"
    );
}

#[test]
fn every_pass_draws_one_frame() {
    let mut driver = common::Driver::new(article());
    let before = driver.widget.front_end().frame_state().stats().frame;
    driver.pass(click_at(egui::pos2(160.0, 60.0)));
    driver.pass(vec![egui::Event::Text("x".to_owned())]);
    driver.pass(vec![egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    assert_eq!(
        driver.widget.front_end().frame_state().stats().frame - before,
        3
    );
}
