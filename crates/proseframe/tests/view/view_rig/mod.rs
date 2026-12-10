#![allow(unreachable_pub)]

use proseframe::adapter::front_end::clipboard::Pasteboard;
use proseframe::engine::Command;
use proseframe::model::Document;
use proseframe::view::test_host::{Drawn, TestHost};
use proseframe::view::theme::Color;
use proseframe::view::typography::{Scaled, Typography};
use proseframe::view::{MonoShaper, Rect};

pub mod docs;

use crate::harness::{Built, StartSelection};

pub const SHAPER: MonoShaper = MonoShaper { advance: 10.0 };
pub const ADVANCE: f32 = 10.0;
pub const ROW: f32 = 20.0;
pub const WIDTH: f32 = 400.0;
pub const BORDER: f32 = 1.0;
pub const MIN_COLUMN_WIDTH: f32 = 25.0;
pub const PADDING: f32 = 0.0;

pub fn typography() -> Typography {
    let mut t = Typography::with_family("Mono", None);
    t.body_size = 10.0;
    t.body_line_height = ROW;
    t.heading_sizes = [10.0; 6];
    t.heading_line_heights = [ROW; 6];
    t.block_gap = 10.0;
    t.heading_gap_before = 0.0;
    t.list_indent = 30.0;
    t.quote_inset = 20.0;
    t.quote_bar_width = Scaled {
        fraction: 0.15,
        min: 2.0,
        max: 4.0,
    };
    t.cell_padding_x = 10.0;
    t.cell_padding_y = 5.0;
    t.table.border = BORDER;
    t.table.min_column_width = MIN_COLUMN_WIDTH;
    t.code_inset = 4.0;
    t.code_inset_y = 3.0;
    t.code_block_padding = 14.0;
    t.code_size = 0.9;
    t.padding = PADDING;
    t
}

#[derive(Default)]
pub struct Board {
    pub text: Option<String>,
    pub html: Option<String>,
    pub token: Option<String>,
}

impl Pasteboard for Board {
    fn read_text(&mut self) -> Option<String> {
        self.text.clone()
    }
    fn read_html(&mut self) -> Option<String> {
        self.html.clone()
    }
    fn read_token(&mut self) -> Option<String> {
        self.token.clone()
    }
    fn write_text(&mut self, text: &str, token: Option<&str>) {
        self.text = Some(text.to_owned());
        self.token = token.map(str::to_owned);
    }
    fn write_html(&mut self, html: &str) {
        self.html = Some(html.to_owned());
    }
}

pub fn rects_in(drawn: &[Drawn], color: Color) -> Vec<Rect> {
    drawn
        .iter()
        .filter(|d| d.fill() == Some(color))
        .filter_map(Drawn::rect)
        .collect()
}

pub fn host_unlaid(doc: Document) -> TestHost {
    let mut typography = typography();
    typography.max_width = WIDTH;
    let mut host = TestHost::with(doc, typography, SHAPER);
    host.size = (WIDTH, 600.0);
    host.frame_state_mut().set_overscan(0.0);
    host
}

pub fn host_over(doc: Document) -> TestHost {
    let mut host = host_unlaid(doc);
    host.prepare();
    host
}

pub fn host_for(start: &Built) -> TestHost {
    let mut host = host_over(start.document());
    match start.start_selection() {
        StartSelection::Text(s) => host.editor.set_selection(s).expect("selection"),
        StartSelection::Cells { anchor, head } => {
            host.editor
                .execute(Command::SelectCells { anchor, head })
                .expect("a cell selection");
        }
    }
    host.prepare();
    host
}
