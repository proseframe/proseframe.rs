use std::rc::Rc;

use gpui::{AppContext, Bounds, TestAppContext, point, px, size};
use proseframe::engine::SurfaceConfig;
use proseframe::engine::hidden::{HiddenRange, HiddenText};
use proseframe::gpui::shaper::GpuiShaper;
use proseframe::model::{Contents, testing};
use proseframe::view::Theme;
use proseframe::view::clock::ManualClock;
use proseframe::view::typography::Typography;

struct Fixed(Vec<HiddenRange>);

impl HiddenText for Fixed {
    fn hidden(&self, _: &Contents) -> Vec<HiddenRange> {
        self.0.clone()
    }
}

#[gpui::test]
fn the_exposed_runs_read_around_hidden_text(cx: &mut TestAppContext) {
    let mut doc = testing::fresh();
    doc.insert(1, "so um we went").unwrap();
    doc.take_changes();
    let doc = crate::mounted::handle(doc, SurfaceConfig::rich_text(), &ManualClock::new(0));
    doc.with_editor(|editor| {
        editor.set_hidden_text("um", Rc::new(Fixed(vec![HiddenRange::omitted(4..7)])))
    })
    .unwrap();
    let typography = Typography::with_family("Mono", None);
    let window = cx.add_empty_window();
    let view =
        window.update(|_, cx| cx.new(|cx| crate::mounted::view(&doc, typography.clone(), cx)));
    let values = window.update(|window, cx| {
        let shaper = GpuiShaper {
            window,
            typography: typography.clone(),
        };
        view.update(cx, |view, _| {
            let bounds = Bounds {
                origin: point(px(0.0), px(0.0)),
                size: size(px(600.0), px(400.0)),
            };
            view.prepaint_with(bounds, Theme::light(), &shaper, true);
            view.exposed_text_runs()
                .into_iter()
                .map(|run| run.value)
                .collect::<Vec<String>>()
        })
    });
    assert_eq!(values, vec!["so ".to_owned(), "we went".to_owned()]);
}
