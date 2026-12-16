use crate::engine::{Command, Keystroke};
use crate::model::ModelError;
use crate::view::a11y::{RunPosition, TextRunNode};
use crate::view::accessible::{A11yNode, A11yRequest, A11ySnapshot};
use crate::view::clipboard::{Copied, PastePayload, Pasteboard};
use crate::view::control::{self, Response as Answer};
use crate::view::extension::{PointerInput, PointerKind};
use crate::view::fit::Fitted;
use crate::view::front_end::Bound;
use crate::view::layout::Rect;
use crate::view::node::{ExposedNode, InsetsInvalidator};
use std::rc::Rc;

use super::paint::{Painting, Plan, Replay};
use super::run_key;
use super::toolkit::{
    Area, ClipContent, ClipKinds, Clipboard, Event, ImeAnswer, ImeEvent, ImeQuery, Pointer,
    Surface, Toolkit,
};

/// What one door call came to, beyond what it asked of the toolkit
/// through [`Toolkit::platform`].
#[derive(Debug, Default)]
#[non_exhaustive]
pub struct Response {
    /// The view used the event: stop the toolkit from handing it on.
    pub consumed: bool,
    /// How many changes to the document this call made or took in: the
    /// "on change" notice. A selection that moved is not one.
    pub changed: u64,
    /// The new height of a view fitted to its content, when it changed:
    /// lay the view out again at it.
    pub height: Option<f32>,
    /// Edits the engine or the store refused, which the view cannot show
    /// and must not swallow: report them.
    pub failed: Vec<ModelError>,
    /// Commands a view bound to a field of another document hands on to
    /// that document ([`crate::engine::Outcome::Forward`]): run them there.
    pub forwarded: Vec<Command>,
}

impl Response {
    /// Take in what a later call came to, as one response for both: for
    /// an adapter that frames twice in one draw ([`Framed::again`]) or
    /// gathers a pass's events before it reports them. The latest height
    /// wins; the rest adds up.
    pub fn merge(&mut self, other: Response) {
        self.consumed |= other.consumed;
        self.changed += other.changed;
        if other.height.is_some() {
            self.height = other.height;
        }
        self.failed.extend(other.failed);
        self.forwarded.extend(other.forwarded);
    }
}

/// One frame's accessibility snapshot: the runs and the selection, and
/// what the editor's node says about itself. [`View::accessibility`](crate::adapter::front_end::View::accessibility)
/// turns it into AccessKit nodes; a toolkit that builds its tree after
/// the frame, away from the view, keeps [`Framed::accessible`] and calls
/// [`Accessible::tree`](crate::adapter::front_end::Accessible::tree) itself.
#[derive(Clone, Debug)]
pub struct Accessible {
    /// The runs, the named inlines over them, and the selection, in the
    /// toolkit's space.
    pub snapshot: A11ySnapshot,
    /// The editor's node: a text input or a document, read-only or not,
    /// taking edits or not.
    pub node: A11yNode,
    /// The hint an empty document shows, which the editor's node announces
    /// as its placeholder
    /// ([`crate::extension::layout::DocumentLayout::set_empty_hint`]).
    pub placeholder: Option<String>,
}

/// What [`View::frame`](crate::adapter::front_end::View::frame) came to.
#[derive(Debug)]
#[non_exhaustive]
pub struct Framed {
    /// The accessibility snapshot, when [`Area::accessible`] asked for one.
    pub accessible: Option<Accessible>,
    /// Where document `(0, 0)` was drawn, in the toolkit's space: what
    /// pointer events are resolved against until the next frame.
    pub origin: (f32, f32),
    /// The nodes this frame shows that a view is registered for
    /// ([`crate::extension::node`]): host a live element for each, at its
    /// frame (document space; add [`Framed::origin`]), and for no other.
    pub nodes: Vec<ExposedNode>,
    /// For a view fitted to its content, what the host's scroller should
    /// bring into view, in the view's own coordinates: the caret or a
    /// revealed range.
    pub host_reveal: Option<Rect>,
    /// For a view fitted to its content, how far a drag outside it asks
    /// the host's scroller to scroll, in pixels down.
    pub host_scroll: Option<f32>,
    /// What the frame took in: changes, a new height, failures.
    pub response: Response,
    pub(crate) again: InsetsInvalidator,
}

impl Framed {
    /// Whether to frame again before this frame is shown: a hosted
    /// element asked for more or less room while the toolkit laid it out
    /// ([`Framed::nodes`]). Ask after hosting them, and if it answers
    /// `true`, call [`View::frame`](crate::adapter::front_end::View::frame) again within the same draw: the
    /// element then gets its room in the frame it asked in.
    pub fn again(&self) -> bool {
        self.again.is_pending()
    }
}

/// What assistive technology asks of the view, its nodes named by
/// [`TreeNode::key`](crate::adapter::front_end::TreeNode::key) (a run's key, and the character in it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum A11yAction<'a> {
    /// Select from `anchor` to `focus`.
    SetSelection {
        /// The run's key and the character index in it.
        anchor: (u64, usize),
        /// The run's key and the character index in it.
        focus: (u64, usize),
    },
    /// Replace the selection with the text.
    ReplaceSelection(&'a str),
    /// Replace the whole text.
    SetValue(&'a str),
    /// Scroll the run with the key into view.
    ScrollIntoView(u64),
}

#[derive(Clone, Copy, Debug)]
struct LastPress {
    at: (f32, f32),
    ms: u64,
    count: usize,
}

const CLICK_DISTANCE: f32 = 6.0;
const CLICK_DELAY_MS: u64 = 300;

pub(crate) struct Board<'a> {
    clipboard: &'a mut dyn Clipboard,
    read: Option<ClipContent>,
    out: ClipContent,
    wrote: bool,
}

impl<'a> Board<'a> {
    #[allow(dead_code, reason = "the GPUI adapter uses it")]
    pub(crate) fn lent(clipboard: &'a mut dyn Clipboard) -> Board<'a> {
        Board::new(clipboard)
    }

    fn new(clipboard: &'a mut dyn Clipboard) -> Board<'a> {
        Board {
            clipboard,
            read: None,
            out: ClipContent::default(),
            wrote: false,
        }
    }

    fn content(&mut self) -> &ClipContent {
        self.read
            .get_or_insert_with(|| self.clipboard.read(ClipKinds::ALL))
    }

    pub(crate) fn flush(self) {
        if self.wrote {
            self.clipboard.write(&self.out);
        }
    }
}

impl Pasteboard for Board<'_> {
    fn read_text(&mut self) -> Option<String> {
        self.content().text.clone()
    }

    fn read_html(&mut self) -> Option<String> {
        self.content().html.clone()
    }

    fn read_token(&mut self) -> Option<String> {
        self.content().token.clone()
    }

    fn write_text(&mut self, text: &str, token: Option<&str>) {
        self.out = ClipContent {
            text: Some(text.to_owned()),
            html: None,
            token: token.map(str::to_owned),
        };
        self.wrote = true;
    }

    fn write_html(&mut self, html: &str) {
        self.out.html = Some(html.to_owned());
        self.wrote = true;
    }
}

fn write_copied(copied: Option<Copied>, clipboard: &mut dyn Clipboard) {
    if let Some(copied) = copied {
        clipboard.write(&ClipContent {
            text: Some(copied.text),
            html: copied.html,
            token: copied.token,
        });
    }
}

fn took(took: bool) -> Answer {
    let mut answer = Answer::ignored();
    answer.consumed = took;
    answer.redraw = took;
    answer
}

pub(crate) struct Painted {
    pub(crate) accessible: Option<Accessible>,
    pub(crate) origin: (f32, f32),
    pub(crate) nodes: Vec<ExposedNode>,
    pub(crate) host_reveal: Option<Rect>,
    pub(crate) host_scroll: Option<f32>,
}

#[derive(Debug, Default)]
pub(crate) struct Seam {
    last_press: Option<LastPress>,
    pub(crate) origin: (f32, f32),
    runs: Vec<TextRunNode>,
    pub(crate) accessible: Option<Accessible>,
    pub(crate) replay: Replay,
    pub(crate) painting: Option<Rc<Painting>>,
}

impl Seam {
    pub(crate) fn respond(b: &mut Bound<'_>, answer: Answer, kit: &mut Toolkit<'_>) -> Answer {
        if answer.focus && !b.core.is_focused() {
            b.core.set_focused(true);
            kit.platform.request_focus();
        }
        if answer.redraw || answer.animate {
            kit.platform.request_frame(None);
        }
        answer
    }

    pub(crate) fn announce(b: &mut Bound<'_>, consumed: bool) -> Response {
        Response {
            consumed,
            changed: b.core.take_document_changes(b.layout),
            height: b.core.take_height_change(),
            failed: b.core.take_failures(),
            forwarded: b.core.take_forwarded(),
        }
    }

    fn clicks(&mut self, at: (f32, f32), now: u64) -> usize {
        let near = |a: (f32, f32)| (a.0 - at.0).hypot(a.1 - at.1) <= CLICK_DISTANCE;
        let count = match self.last_press {
            Some(last) if now.saturating_sub(last.ms) <= CLICK_DELAY_MS && near(last.at) => {
                last.count + 1
            }
            _ => 1,
        };
        self.last_press = Some(LastPress { at, ms: now, count });
        count
    }

    pub(crate) fn event(
        &mut self,
        b: &mut Bound<'_>,
        event: Event,
        kit: &mut Toolkit<'_>,
    ) -> Answer {
        let shaper = kit.shaper;
        let answer = match event {
            Event::Pointer(pointer) => self.pointer(b, pointer, kit),
            Event::Wheel { dy } => {
                let mut board = Board::new(kit.clipboard);
                let answer = b.wheel(dy, shaper, &mut board);
                board.flush();
                answer
            }
            Event::Key(key) => Self::key(b, &key, kit),
            Event::Text(text) => {
                if !b.core.is_focused() || text.chars().any(char::is_control) {
                    Answer::ignored()
                } else {
                    took(b.insert_from_input(None, &text))
                }
            }
            Event::Paste(content) if b.core.is_focused() => {
                let payload = PastePayload {
                    text: content.text.unwrap_or_default(),
                    html: content.html,
                    token: content.token,
                };
                let (answer, copied) = b.paste(payload, shaper);
                write_copied(copied, kit.clipboard);
                answer
            }
            Event::Copy if b.core.is_focused() => {
                let (answer, copied) = b.copy(shaper);
                write_copied(copied, kit.clipboard);
                answer
            }
            Event::Cut if b.core.is_focused() => {
                let (answer, copied) = b.cut(shaper);
                write_copied(copied, kit.clipboard);
                answer
            }
            Event::Paste(_) | Event::Copy | Event::Cut => Answer::ignored(),
            Event::Focus(focused) => {
                b.core.set_focused(focused);
                kit.platform.request_frame(None);
                Answer::ignored()
            }
        };
        kit.platform.set_cursor(b.core.cursor());
        Self::respond(b, answer, kit)
    }

    fn key(b: &mut Bound<'_>, key: &Keystroke, kit: &mut Toolkit<'_>) -> Answer {
        let escape = key.key == "escape" && b.core.gesture().is_some();
        if !b.core.is_focused() && !escape {
            return Answer::ignored();
        }
        let mut board = Board::new(kit.clipboard);
        let answer = b.key_down(key, kit.shaper, &mut board);
        board.flush();
        answer
    }

    fn pointer(&mut self, b: &mut Bound<'_>, pointer: Pointer, kit: &mut Toolkit<'_>) -> Answer {
        if pointer.kind == PointerKind::Down {
            if !pointer.inside {
                return Answer::ignored();
            }
            if !b.core.is_focused() {
                b.core.set_focused(true);
                kit.platform.request_focus();
            }
            b.accept_marked_text();
        }
        let now = pointer.ms.unwrap_or_else(|| b.core.clock().now_ms());
        let click_count = match pointer.kind {
            PointerKind::Down => pointer
                .clicks
                .unwrap_or_else(|| self.clicks(pointer.at, now)),
            _ => pointer.clicks.unwrap_or(0),
        };
        let mut input = match pointer.kind {
            PointerKind::Down => PointerInput::down(pointer.at),
            PointerKind::Move => PointerInput::moved(pointer.at, pointer.button.is_some()),
            PointerKind::Up => PointerInput::up(pointer.at),
        };
        if pointer.kind != PointerKind::Move {
            input.button = pointer.button;
        }
        input.click_count = click_count;
        input.modifiers = pointer.modifiers;
        input.inside = pointer.inside;
        let shaper = kit.shaper;
        let mut board = Board::new(kit.clipboard);
        let answer = if input.kind == PointerKind::Move {
            let mut answer = b.pointer_anywhere(input, shaper, &mut board);
            let gesture =
                b.core.edit_state().is_drag_selecting() || b.core.edit_state().is_resizing();
            if !answer.consumed && (input.inside || gesture) {
                answer.merge(b.pointer_on_view(input, shaper, &mut board));
            }
            answer
        } else {
            b.pointer_on_view(input, shaper, &mut board)
        };
        board.flush();
        answer
    }

    pub(crate) fn measure(b: &mut Bound<'_>, width: f32, kit: &Toolkit<'_>) -> Fitted {
        #[cfg_attr(not(feature = "reflow"), allow(unused_mut))]
        let mut fitted = b.measure(kit.shaper, width);
        #[cfg(feature = "reflow")]
        if let Some(height) = b.reflow_height() {
            fitted.height = height;
        }
        fitted
    }

    pub(crate) fn frame(
        &mut self,
        b: &mut Bound<'_>,
        area: Area,
        kit: &mut Toolkit<'_>,
        surface: &mut dyn Surface,
    ) -> Painted {
        b.core.set_scale(area.scale);
        if let Some(focused) = area.focused {
            b.core.set_focused(focused);
        }
        let shaper = kit.shaper;
        let window_focused = area.window_focused;
        let (autoscrolled, host_scroll) = if area.still {
            (false, None)
        } else {
            let fitted = b.core.sizing().fit().is_some();
            b.core
                .controller_mut()
                .set_visible(area.visible.filter(|_| fitted));
            let autoscrolled = b.autoscroll(shaper).is_some();
            (
                autoscrolled,
                b.core.controller_mut().take_autoscroll_request(),
            )
        };
        let size = b.frame_size(shaper, area.size);
        let prepared = b.prepare(shaper, size);
        let origin = if area.still {
            b.core.controller_mut().set_origin(Some(area.origin));
            area.origin
        } else {
            b.place(area.origin, size.0, prepared.viewport)
        };
        let snapshot = area
            .accessible
            .then(|| b.a11y_snapshot(&prepared.blocks, origin));
        let mut board = Board::new(kit.clipboard);
        let effects = control::apply_prepared(prepared.effects, &mut board);
        board.flush();
        if effects.focus && !b.core.is_focused() {
            b.core.set_focused(true);
            kit.platform.request_focus();
        }
        self.origin = origin;
        self.accessible = snapshot.map(|snapshot| Accessible {
            snapshot,
            node: b.core.a11y_node(),
            placeholder: b.layout.empty_hint().map(str::to_owned),
        });
        if let Some(accessible) = &self.accessible {
            self.runs.clone_from(&accessible.snapshot.runs);
        }

        let size_rect = Rect::new(area.origin.0, area.origin.1, size.0, size.1);
        let caret_visible = if area.still {
            b.core.caret_blinks(window_focused) || b.core.caret_kept_visible(window_focused)
        } else {
            b.core.caret_visible(window_focused)
        };
        let host_reveal = prepared.host_reveal;
        #[cfg(feature = "reflow")]
        let (blocks, nodes, motion) = match prepared.reflow {
            Some(motion) => (motion.blocks.clone(), motion.nodes.clone(), Some(motion)),
            None => (prepared.blocks, prepared.nodes, None),
        };
        #[cfg(not(feature = "reflow"))]
        let (blocks, nodes) = (prepared.blocks, prepared.nodes);
        let mut painting = Painting {
            steps: prepared.steps,
            blocks,
            nodes,
            frame: prepared.frame,
            annotations: prepared.annotations,
            caret_visible,
            origin,
            clip: (!area.still).then_some(size_rect),
            pieces: Vec::new(),
            #[cfg(feature = "reflow")]
            motion,
        };
        let backdrop = (!area.still).then(|| b.core.theme().background);
        painting.pieces = self.replay.pieces(
            &painting,
            backdrop,
            &Plan {
                area: size_rect,
                scale: area.scale,
                typography: b.layout.typography(),
                extensions: &b.core.extensions,
            },
        );
        let walked = painting.walk(
            &mut b.core.extensions,
            b.layout.typography(),
            shaper,
            surface,
        );
        let nodes = painting.nodes.clone();
        self.painting = walked.declined.then(|| Rc::new(painting));
        let animate = walked.animate;
        if animate || effects.animate || autoscrolled || host_scroll.is_some() {
            kit.platform.request_frame(None);
        }
        if !area.still
            && let Some(wait) = b.core.next_blink(window_focused)
        {
            kit.platform.request_frame(Some(wait));
        }
        kit.platform.set_cursor(b.core.cursor());
        Painted {
            accessible: self.accessible.clone(),
            origin,
            nodes,
            host_reveal,
            host_scroll,
        }
    }

    pub(crate) fn ime(b: &mut Bound<'_>, event: ImeEvent, kit: &mut Toolkit<'_>) -> Answer {
        let took_it = match event {
            ImeEvent::Mark {
                replacing,
                text,
                caret,
            } => b.replace_and_mark(replacing, &text, caret),
            ImeEvent::Commit { replacing, text } => b.insert_from_input(replacing, &text),
            ImeEvent::DeleteSurrounding { before, after } => b.delete_surrounding(before, after),
            ImeEvent::Accept => b.accept_marked_text(),
        };
        Self::respond(b, took(took_it), kit)
    }

    pub(crate) fn ime_query(
        &self,
        b: &mut Bound<'_>,
        query: ImeQuery,
        kit: &Toolkit<'_>,
    ) -> ImeAnswer {
        use crate::view::ime;
        let shaper = kit.shaper;
        let origin = self.origin;
        let to_window = move |r: Rect| r.translated(origin.0, origin.1);
        match query {
            ImeQuery::Selected => {
                let (range, reversed) = ime::selected_range_utf16(b.editor, b.layout);
                ImeAnswer::Selected { range, reversed }
            }
            ImeQuery::Marked => ImeAnswer::Marked(ime::marked_range_utf16(b.editor, b.layout)),
            ImeQuery::Text(range) => {
                let (text, actual) = ime::text_for_range(b.editor, b.layout, range);
                ImeAnswer::Text { text, actual }
            }
            ImeQuery::Rect(range) => ImeAnswer::Rect(to_window(ime::bounds_for_range(
                b.editor, b.layout, &range, shaper,
            ))),
            ImeQuery::CandidateRect => ImeAnswer::Rect(to_window(b.ime_caret_rect(shaper))),
            ImeQuery::Index(at) => {
                let (pos, _) = b.layout.hit_test(
                    b.editor.document(),
                    at.0 - origin.0,
                    at.1 - origin.1,
                    shaper,
                );
                ImeAnswer::Index(Some(ime::utf16_of(b.editor, b.layout, pos)))
            }
        }
    }

    pub(crate) fn accessibility_action(
        &mut self,
        b: &mut Bound<'_>,
        action: A11yAction<'_>,
        kit: &mut Toolkit<'_>,
    ) -> Answer {
        let run_of = |runs: &[TextRunNode], key: u64| {
            runs.iter().position(|run| run_key(run, run.chunk) == key)
        };
        let runs = std::mem::take(&mut self.runs);
        let request = match action {
            A11yAction::SetSelection { anchor, focus } => {
                match (run_of(&runs, anchor.0), run_of(&runs, focus.0)) {
                    (Some(a), Some(f)) => Some(A11yRequest::SetSelection {
                        anchor: RunPosition {
                            run: a,
                            character_index: anchor.1,
                        },
                        focus: RunPosition {
                            run: f,
                            character_index: focus.1,
                        },
                    }),
                    _ => None,
                }
            }
            A11yAction::ReplaceSelection(text) => Some(A11yRequest::ReplaceSelection(text)),
            A11yAction::SetValue(text) => Some(A11yRequest::SetValue(text)),
            A11yAction::ScrollIntoView(key) => run_of(&runs, key).map(A11yRequest::ScrollIntoView),
        };
        let answer = match request {
            Some(request) => Self::request(b, &runs, request, kit),
            None => Answer::ignored(),
        };
        self.runs = runs;
        answer
    }

    pub(crate) fn request(
        b: &mut Bound<'_>,
        runs: &[TextRunNode],
        request: A11yRequest<'_>,
        kit: &mut Toolkit<'_>,
    ) -> Answer {
        let answer = b.a11y_request(runs, request);
        Self::respond(b, answer, kit)
    }
}
