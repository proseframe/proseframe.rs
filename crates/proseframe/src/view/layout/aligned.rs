use std::ops::Range;

use crate::model::Alignment;
use crate::view::shaper::{LineFragment, ShapeRequest, ShapedText, Shaper};
use crate::view::typography::HangingPunctuation;

use super::bidi;
use super::hung;
use super::hyphenated::{Hyphenating, Lines, with_hyphen};
use super::tabbed::Tabbing;
use super::wrapped::Wrapping;
use super::{Indent, Piece};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Setting<'a> {
    pub(super) alignment: Alignment,
    pub(super) widest_stretch: f32,
    pub(super) wrapping: Wrapping,
    pub(super) hyphenating: Hyphenating<'a>,
    pub(super) rtl: bool,
    pub(super) reorders: bool,
    pub(super) tabbing: Tabbing<'a>,
    pub(super) hanging: HangingPunctuation,
}

impl<'a> Setting<'a> {
    pub(super) const START: Setting<'static> = Setting {
        alignment: Alignment::Start,
        widest_stretch: 0.0,
        wrapping: Wrapping::AUTO,
        hyphenating: Hyphenating::OFF,
        rtl: false,
        reorders: false,
        tabbing: Tabbing::PLAIN,
        hanging: HangingPunctuation {
            first: false,
            last: false,
            end: crate::view::typography::HangEnd::Never,
        },
    };

    pub(super) fn with_soft<'b>(
        self,
        soft: &'b [usize],
        glued: &'b [std::ops::Range<usize>],
        openings: &'b [usize],
    ) -> Setting<'b>
    where
        'a: 'b,
    {
        Setting {
            alignment: self.alignment,
            widest_stretch: self.widest_stretch,
            wrapping: self.wrapping,
            hyphenating: self.hyphenating.with_soft(soft, glued, openings),
            rtl: self.rtl,
            reorders: self.reorders,
            tabbing: self.tabbing,
            hanging: self.hanging,
        }
    }
}

struct Row {
    bytes: Vec<usize>,
    visible: Range<usize>,
    spaces: Vec<usize>,
    tabs: Vec<usize>,
    last: Option<char>,
}

impl Row {
    fn of(text: &str) -> Row {
        let mut bytes = Vec::new();
        let mut chars = Vec::new();
        for (byte, ch) in text.char_indices() {
            bytes.push(byte);
            chars.push(ch);
        }
        bytes.push(text.len());
        let start = chars.iter().position(|c| !c.is_whitespace());
        let end = chars.iter().rposition(|c| !c.is_whitespace());
        let visible = match (start, end) {
            (Some(start), Some(end)) => start..end + 1,
            _ => 0..0,
        };
        let tabs: Vec<usize> = (0..chars.len()).filter(|&i| chars[i] == '\t').collect();
        let after_tabs = tabs.last().map_or(0, |&tab| tab + 1);
        let spaces = visible
            .clone()
            .filter(|&i| i >= after_tabs && chars[i] == ' ')
            .collect();
        let last = visible.end.checked_sub(1).map(|i| chars[i]);
        Row {
            bytes,
            visible,
            spaces,
            tabs,
            last,
        }
    }

    fn cuts(&self, widened: bool) -> Vec<usize> {
        let mut cuts = self.tabs.clone();
        if widened {
            cuts.extend(&self.spaces);
            cuts.sort_unstable();
        }
        cuts
    }
}

fn spread(frag: &mut LineFragment, row: &Row, shift: f32, gap: f32) {
    let mut passed = 0;
    for (i, x) in frag.xs.iter_mut().enumerate() {
        while passed < row.spaces.len() && row.spaces[passed] < i {
            passed += 1;
        }
        *x += shift + gap * passed as f32;
    }
}

fn settle(
    frag: &mut LineFragment,
    row: &Row,
    (room, hyphen): (f32, f32),
    setting: Setting<'_>,
    (ends_line, ends): (bool, hung::Ends),
) -> bool {
    const FITS: f32 = 0.01;
    let start = frag.xs.first().copied().unwrap_or(0.0);
    let x = |i: usize| frag.xs.get(i).copied().unwrap_or(start);
    let mut width = x(row.visible.end) - start + hyphen;
    if let Some(last) = row.last
        && hyphen == 0.0
        && row.visible.len() > 1
    {
        let at = row.visible.end - 1;
        let byte = frag.byte_range.start + row.bytes[at];
        if ends.hangs(last, byte, width > room + FITS) {
            width = x(at) - start;
        }
    }
    let slack = room - width;
    if slack <= 0.0 {
        return false;
    }
    match setting.alignment {
        Alignment::Center => spread(frag, row, slack / 2.0, 0.0),
        Alignment::End => spread(frag, row, slack, 0.0),
        Alignment::Justify | Alignment::JustifyAll => {
            let all = setting.alignment == Alignment::JustifyAll;
            let gap = slack / row.spaces.len().max(1) as f32;
            if !(all || !ends_line)
                || row.spaces.is_empty()
                || (!all && gap > setting.widest_stretch)
            {
                return false;
            }
            spread(frag, row, 0.0, gap);
            return true;
        }
        _ => {}
    }
    false
}

pub(super) struct SetRows {
    pub(super) lefts: Vec<f32>,
    pub(super) visual: Vec<Vec<bidi::Run>>,
}

pub(super) fn set_rows(
    shaper: &dyn Shaper,
    request: &ShapeRequest<'_>,
    lines: &mut Lines,
    first_rows: &[usize],
    indent: Indent,
    (setting, levels): (Setting<'_>, &str),
) -> SetRows {
    let mut out = SetRows {
        lefts: Vec::new(),
        visual: Vec::new(),
    };
    let tabbed = levels.contains('\t');
    let ends = setting.hyphenating.ends();
    if setting.alignment == Alignment::Start && !setting.reorders && !tabbed {
        return out;
    }
    let paragraph = setting
        .reorders
        .then(|| bidi::Paragraph::of(levels, setting.rtl));
    let (shaped, hyphens): (&mut ShapedText, &[_]) = (&mut lines.shaped, &lines.hyphens);
    let hyphen_after = |row: usize| {
        hyphens
            .iter()
            .find(|end: &&super::hyphenated::HyphenEnd| end.row == row)
            .map(|end| end.width)
    };
    let starts = |row: usize| row == 0 || first_rows.contains(&row);
    let mut paint = Vec::with_capacity(shaped.fragments.len());
    let mut lefts = Vec::with_capacity(shaped.fragments.len());
    if paragraph.is_some() {
        out.visual = vec![Vec::new(); shaped.fragments.len()];
    }
    for i in 0..shaped.fragments.len() {
        let ends_line = shaped.fragments.get(i + 1).is_none_or(|next| {
            next.byte_range.start != shaped.fragments[i].byte_range.end || starts(next.row)
        });
        let frag = &mut shaped.fragments[i];
        let room = request.wrap_width - indent.of_row(frag.row, starts(frag.row));
        let row = Row::of(&levels[frag.byte_range.clone()]);
        let hyphen = hyphen_after(frag.row);
        let widened = settle(
            frag,
            &row,
            (room, hyphen.unwrap_or(0.0)),
            setting,
            (ends_line, ends),
        );
        let cuts_after = row.cuts(widened);
        if let Some(paragraph) = &paragraph {
            let at = i;
            let arranged = bidi::arrange(
                shaper,
                request,
                paragraph,
                (
                    frag,
                    bidi::Row {
                        room,
                        indent: request.wrap_width - room,
                        hyphen,
                        spaces: &cuts_after,
                    },
                ),
                (setting.rtl, setting.hyphenating.character()),
            );
            for face in arranged.fonts {
                if !shaped.fonts.iter().any(|kept| kept.id == face.id) {
                    shaped.fonts.push(face);
                }
            }
            for (line, left) in arranged.paint {
                paint.push(line);
                lefts.push(left);
            }
            out.visual[at] = arranged.runs;
            continue;
        }
        let mut cuts = vec![0];
        cuts.extend(cuts_after.iter().map(|&space| space + 1));
        cuts.push(row.bytes.len() - 1);
        cuts.dedup();
        for pair in cuts.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let bytes = frag.byte_range.start + row.bytes[a]..frag.byte_range.start + row.bytes[b];
            if bytes.is_empty() {
                continue;
            }
            let piece = Piece::of(request, bytes.clone());
            let alone = if hyphen.is_some() && b + 1 == row.bytes.len() {
                with_hyphen(
                    shaper,
                    &piece.request(request),
                    setting.hyphenating.character(),
                )
            } else {
                shaper.shape(&ShapeRequest {
                    wrap_width: f32::MAX,
                    ..piece.request(request)
                })
            };
            for face in alone.fonts {
                if !shaped.fonts.iter().any(|kept| kept.id == face.id) {
                    shaped.fonts.push(face);
                }
            }
            for mut line in alone.paint {
                line.row = frag.row;
                line.rows = 1;
                line.start_byte += bytes.start;
                lefts.push(frag.xs.get(a).copied().unwrap_or(0.0));
                paint.push(line);
            }
        }
    }
    shaped.paint = paint;
    out.lefts = lefts;
    out
}
