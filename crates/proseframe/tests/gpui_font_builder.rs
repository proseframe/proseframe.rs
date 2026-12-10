//! **The reading family's weights and axis settings reach every font the
//! GPUI front end builds.** A run is set at the typography's weight (its
//! bold weight when bold), code at the mono family's own, and the host's
//! font builder (`proseframe::gpui::fonts::set_font_builder`) has the last
//! word on each font, with the typography's axis settings in hand: the
//! way a host on a GPUI with axis settings spells them, since the front
//! end cannot on GPUIs that have none.
//!
//! In a binary of its own: the builder is one for the process.

use std::sync::Mutex;

use gpui::{Font, FontStyle, FontWeight, Hsla, TestAppContext};
use proseframe::extension::shaper::StyledRun;
use proseframe::gpui::fonts::{FontRequest, set_font_builder};
use proseframe::gpui::shaper::GpuiShaper;
use proseframe::view::theme::MarkColors;
use proseframe::view::typography::{FontVariation, Typography};

fn typography() -> Typography {
    let mut t = Typography::with_family("Reading Variable", None);
    t.mono_family = "Mono".to_owned();
    t.weight = 450.0;
    t.bold_weight = 650.0;
    t.variations = vec![FontVariation::new(*b"CONT", 0.0)];
    t
}

fn font_of(cx: &mut TestAppContext, typography: &Typography, run: StyledRun) -> Font {
    let window = cx.add_empty_window();
    window.update(|window, _| {
        let shaper = GpuiShaper {
            window,
            typography: typography.clone(),
        };
        shaper
            .styled_text_run(&run, false, false, Hsla::default(), MarkColors::default())
            .font
    })
}

fn run(bold: bool, italic: bool, code: bool) -> StyledRun {
    StyledRun {
        len: 1,
        bold,
        italic,
        code,
        ..StyledRun::default()
    }
}

type Asked = (bool, bool, bool, f32, Vec<(String, f32)>);
static ASKED: Mutex<Vec<Asked>> = Mutex::new(Vec::new());

fn recording(request: &FontRequest<'_>, mut font: Font) -> Font {
    let axes: Vec<(String, f32)> = request
        .typography
        .variations
        .iter()
        .filter_map(|axis| Some((axis.tag_str()?.to_owned(), axis.value)))
        .collect();
    ASKED.lock().unwrap().push((
        request.mono,
        request.bold,
        request.italic,
        request.typography.weight,
        axes.clone(),
    ));
    if !request.mono {
        let named: Vec<String> = axes.iter().map(|(tag, v)| format!("{tag}={v}")).collect();
        font.family = format!("{} [{}]", font.family, named.join(",")).into();
    }
    font
}

#[gpui::test]
fn weights_and_axes_reach_the_font_through_the_hosts_builder(cx: &mut TestAppContext) {
    let t = typography();

    assert!(set_font_builder(None).is_none());
    let regular = font_of(cx, &t, run(false, false, false));
    assert_eq!(regular.family.as_ref(), "Reading Variable");
    assert_eq!(regular.weight, FontWeight(450.0));
    assert_eq!(regular.style, FontStyle::Normal);
    let bold_italic = font_of(cx, &t, run(true, true, false));
    assert_eq!(bold_italic.weight, FontWeight(650.0));
    assert_eq!(bold_italic.style, FontStyle::Italic);
    let code = font_of(cx, &t, run(false, false, true));
    assert_eq!(code.family.as_ref(), "Mono");
    assert_eq!(code.weight, FontWeight::NORMAL);
    let mut separate = t.clone();
    separate.bold_family = Some("Reading Bold".to_owned());
    let bold = font_of(cx, &separate, run(true, false, false));
    assert_eq!(bold.family.as_ref(), "Reading Bold");
    assert_eq!(bold.weight, FontWeight::NORMAL, "the bold family is bold");

    let plain = font_of(cx, &Typography::default(), run(false, false, false));
    assert_eq!(plain.weight, FontWeight::NORMAL);
    let plain_bold = font_of(cx, &Typography::default(), run(true, false, false));
    assert_eq!(plain_bold.weight, FontWeight::BOLD);

    assert!(set_font_builder(Some(recording)).is_none());
    let regular = font_of(cx, &t, run(false, false, false));
    let code = font_of(cx, &t, run(false, false, true));
    assert_eq!(regular.family.as_ref(), "Reading Variable [CONT=0]");
    assert_eq!(regular.weight, FontWeight(450.0));
    assert_eq!(code.family.as_ref(), "Mono");
    let asked = ASKED.lock().unwrap().clone();
    let axes = vec![("CONT".to_owned(), 0.0)];
    assert!(asked.contains(&(false, false, false, 450.0, axes.clone())));
    assert!(asked.contains(&(true, false, false, 450.0, axes)));

    assert!(set_font_builder(None).is_some());
    let after = font_of(cx, &t, run(false, false, false));
    assert_eq!(after.family.as_ref(), "Reading Variable", "taken away");
}
