use std::cell::RefCell;
use std::rc::Rc;

use crate::engine::hidden::BlockHiding;
use crate::model::inline::TokenRole;
use crate::model::schema::BlockContent;
use crate::model::spans::TextRun;
use crate::model::{Block, Document, InstanceId, InstanceKind, Mark, Payload};
use crate::view::extension::{ColoredRange, TextBlock};
use crate::view::layout::{
    DocumentLayout, LaidOutAtom, LaidOutDrawn, LaidOutToken, color_runs, drawn, styled_run,
};
use crate::view::look::{Inked, Look};
use crate::view::shaper::{Shaper, StyledRun};
use crate::view::theme::Color;
use crate::view::typography::{BlockStyle, TextCase};

pub(super) struct BlockText {
    pub(super) text: String,
    pub(super) styled: Vec<StyledRun>,
    pub(super) atoms: Vec<LaidOutAtom>,
    pub(super) tokens: Vec<LaidOutToken>,
    pub(super) hiding: BlockHiding,
    pub(super) drawn: Vec<LaidOutDrawn>,
    pub(super) looked: Vec<Looked>,
    pub(super) cases: Vec<TextCase>,
}

pub(super) struct Looked {
    pub(super) range: std::ops::Range<usize>,
    pub(super) mark: Mark,
}

#[derive(Debug)]
pub(crate) struct SpokenBlock {
    pub(crate) key: u64,
    pub(crate) atom: bool,
    pub(crate) text: String,
    pub(crate) atoms: Vec<LaidOutAtom>,
    pub(crate) tokens: Vec<LaidOutToken>,
    pub(crate) hiding: BlockHiding,
    pub(crate) drawn: Vec<LaidOutDrawn>,
    pub(crate) rtl: bool,
    pub(crate) runs: RefCell<Option<Rc<crate::view::a11y::CachedRuns>>>,
}

impl DocumentLayout {
    pub(super) fn block_text(
        &mut self,
        doc: &Document,
        index: usize,
        block: &Block,
        style: &BlockStyle,
        hiding: BlockHiding,
        shaper: Option<&dyn Shaper>,
    ) -> BlockText {
        let runs = doc.block_runs(index).unwrap_or_default();
        let mut text = String::new();
        let mut styled = Vec::with_capacity(runs.len());
        let mut atoms: Vec<LaidOutAtom> = Vec::new();
        let mut token_runs: Vec<(usize, InstanceId, TokenRole)> = Vec::new();
        let mut looked: Vec<Looked> = Vec::new();
        let mut run_cases: Vec<(usize, TextCase)> = Vec::new();
        let mut char_offset = 0;
        let shown = std::mem::take(&mut self.slots[index].shown);
        for run in runs.iter() {
            let letters = with_shown_letters(&run.text, char_offset, &shown);
            let letters = letters.as_deref().unwrap_or(&run.text);
            text.push_str(letters);
            let mut styled_one = spaced_run(
                styled_run(letters.len(), &run.formatting, &self.typography),
                style,
            );
            let chars = run.text.chars().count();
            let mut case = style.case;
            if shaper.is_some()
                && (!self.looks.mark_looks.is_empty() || !self.looks.annotation_looks.is_empty())
            {
                case = self
                    .look_at(
                        doc,
                        run,
                        char_offset..char_offset + chars,
                        (&mut styled_one, style.font_size),
                        &mut looked,
                    )
                    .unwrap_or(case);
            }
            if styled_one.code {
                case = TextCase::None;
            }
            if shaper.is_some() {
                run_cases.push((chars, case));
            }
            styled.push(styled_one);
            if let Some((id, role)) = run.token() {
                token_runs.push((char_offset, id.clone(), role));
            }
            if let Some(id) = run.atom() {
                let meta = doc.atom_meta(id).unwrap_or_default();
                let fallback = crate::model::atoms::fallback_text(&meta, id.family());
                atoms.push(LaidOutAtom {
                    offset: char_offset,
                    id: id.clone(),
                    meta,
                    text: fallback,
                    default_width: 0.0,
                    requested_width: 0.0,
                    placeholders: 0,
                    renderer: None,
                    view: None,
                });
            }
            char_offset += chars;
        }
        let run_cases = if run_cases.iter().all(|(_, case)| *case == TextCase::None) {
            Vec::new()
        } else {
            run_cases
        };
        self.slots[index].shown = shown;
        if !hiding.is_empty() {
            atoms.retain(|atom| !hiding.hides(atom.offset));
            token_runs.retain(|(offset, _, _)| !hiding.hides(*offset));
        }
        if shaper.is_some() && !self.registry.text_colors.is_empty() {
            let request = TextBlock {
                index,
                block,
                text: &text,
            };
            let answers: Vec<Vec<ColoredRange>> = self
                .registry
                .text_colors
                .iter()
                .map(|(_, colors)| colors.colors(&request))
                .collect();
            let ranges: Vec<ColoredRange> = answers.iter().flatten().cloned().collect();
            if !ranges.is_empty() {
                styled = color_runs(&text, &styled, &ranges);
            }
            self.slots[index].colored = Some(answers);
        }
        let mut tokens = if token_runs.is_empty() {
            Vec::new()
        } else {
            let start = self.block_start(index) + 1;
            self.ask_tokens(doc, start, &token_runs, style, shaper)
        };
        if self.slots[index].drawn.is_empty() && self.slots[index].preview.is_none() {
            return BlockText {
                cases: char_cases(&run_cases, &[], style.case),
                text,
                styled,
                atoms,
                tokens,
                hiding,
                drawn: Vec::new(),
                looked,
            };
        }
        let typography = &self.typography;
        let spliced = drawn::splice(
            &text,
            &styled,
            &mut atoms,
            &mut tokens,
            &hiding,
            &self.slots[index].drawn,
            self.slots[index].preview.as_ref(),
            |len, marks, color| StyledRun {
                color: color.map(Color::rgba),
                ..spaced_run(styled_run(len, marks, typography), style)
            },
        );
        BlockText {
            cases: char_cases(&run_cases, &spliced.drawn, style.case),
            text: spliced.text,
            styled: spliced.runs,
            atoms,
            tokens,
            hiding: spliced.hiding,
            drawn: spliced.drawn,
            looked,
        }
    }

    fn look_at(
        &self,
        doc: &Document,
        run: &TextRun,
        chars: std::ops::Range<usize>,
        (styled, font_size): (&mut StyledRun, f32),
        looked: &mut Vec<Looked>,
    ) -> Option<TextCase> {
        let payloads: Vec<(&Look, &InstanceId, Payload)> = run
            .instances
            .iter()
            .filter(|(_, kind)| **kind == InstanceKind::Range)
            .filter_map(|(id, _)| {
                let look = self.looks.annotation_looks.get(id.family())?;
                if !look.has_glyphs() {
                    return None;
                }
                Some((look, id, doc.annotation(id)?.payload().clone()))
            })
            .collect();
        let mut glyphs: Vec<(&Look, Inked<'_>)> = Vec::new();
        for (look, id, payload) in &payloads {
            let inked = Inked::of_annotation(&self.theme, doc, id, payload);
            if look.shows(&inked) {
                glyphs.push((look, inked));
            }
        }
        for mark in &run.formatting {
            let Some(look) = self.looks.mark_looks.get(&mark.name) else {
                continue;
            };
            let inked = Inked::of_mark(&self.theme, doc, mark);
            if !look.shows(&inked) {
                continue;
            }
            if look.has_glyphs() {
                glyphs.push((look, inked));
            }
            if !look.wants_rows() {
                continue;
            }
            match looked
                .iter_mut()
                .rev()
                .find(|l| l.mark == *mark && l.range.end == chars.start)
            {
                Some(last) => last.range.end = chars.end,
                None => looked.push(Looked {
                    range: chars.clone(),
                    mark: mark.clone(),
                }),
            }
        }
        glyphs.sort_by_key(|(look, _)| look.ranked());
        let mut case = None;
        for (look, inked) in &glyphs {
            look.style_glyphs(styled, inked, font_size);
            case = look.text_case().or(case);
        }
        case
    }

    pub(crate) fn spoken(&mut self, doc: &Document, index: usize) -> Rc<SpokenBlock> {
        if let Some(spoken) = &self.slots[index].spoken {
            return Rc::clone(spoken);
        }
        let slot = &self.slots[index];
        let (key, block, hiding) = (slot.key, slot.block.clone(), slot.hiding.clone());
        let atom = doc
            .schema()
            .block(&block.type_name)
            .is_some_and(|spec| spec.content == BlockContent::Atom);
        let mono = self.style_of(doc.schema(), &block, Some(key)).mono;
        let text = if hiding.whole {
            BlockText {
                text: String::new(),
                styled: Vec::new(),
                atoms: Vec::new(),
                tokens: Vec::new(),
                hiding,
                drawn: Vec::new(),
                looked: Vec::new(),
                cases: Vec::new(),
            }
        } else {
            let style = self.style_of(doc.schema(), &block, Some(key));
            self.block_text(doc, index, &block, &style, hiding, None)
        };
        self.tally.spoken_built += 1;
        let rtl = crate::model::TextDirection::of(&block).is_rtl_paragraph(mono, &text.text);
        let spoken = Rc::new(SpokenBlock {
            key,
            atom,
            rtl,
            text: text.text,
            atoms: text.atoms,
            tokens: text.tokens,
            hiding: text.hiding,
            drawn: text.drawn,
            runs: RefCell::new(None),
        });
        self.slots[index].spoken = Some(Rc::clone(&spoken));
        if !spoken.atoms.is_empty() || !spoken.tokens.is_empty() {
            self.note_object_users(index);
        }
        spoken
    }
}

fn with_shown_letters(
    text: &str,
    at: usize,
    shown: &[(usize, crate::engine::drawn::DrawnRun)],
) -> Option<String> {
    let chars = text.chars().count();
    let first = shown.partition_point(|(offset, run)| offset + run.replaces <= at);
    let over = &shown[first..];
    if over.first().is_none_or(|(offset, _)| *offset >= at + chars) {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let mut over = over.iter().peekable();
    let mut letters: Option<(usize, std::str::Chars<'_>, usize)> = None;
    for (i, c) in (at..).zip(text.chars()) {
        if letters.as_ref().is_some_and(|(_, _, end)| i >= *end) {
            letters = None;
        }
        if letters.is_none()
            && let Some((offset, run)) = over.peek()
            && *offset <= i
        {
            let mut shown_chars = run.text.chars();
            for _ in *offset..i {
                shown_chars.next();
            }
            letters = Some((*offset, shown_chars, offset + run.replaces.min(run.len())));
            over.next();
        }
        match letters
            .as_mut()
            .and_then(|(_, shown_chars, _)| shown_chars.next())
        {
            Some(letter) => out.push(letter),
            None => out.push(c),
        }
    }
    Some(out)
}

fn char_cases(
    runs: &[(usize, TextCase)],
    drawn: &[LaidOutDrawn],
    block: TextCase,
) -> Vec<TextCase> {
    if runs.is_empty() && (block == TextCase::None || drawn.is_empty()) {
        return Vec::new();
    }
    let mut own = runs
        .iter()
        .flat_map(|&(chars, case)| std::iter::repeat_n(case, chars));
    let mut out = Vec::new();
    let mut laid = 0;
    for run in drawn {
        while laid < run.start {
            out.push(own.next().unwrap_or_default());
            laid += 1;
        }
        out.extend(std::iter::repeat_n(block, run.len));
        laid += run.len;
    }
    out.extend(own);
    out
}

fn spaced_run(run: StyledRun, style: &BlockStyle) -> StyledRun {
    if run.code {
        return run;
    }
    StyledRun {
        italic: run.italic || style.italic,
        letter_spacing: style.spacing.letter_at(style.font_size),
        features: style.features,
        ..run
    }
}
