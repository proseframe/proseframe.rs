use std::ops::Range;

use crate::view::ime;
use crate::view::seam::ImeEvent;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Intent {
    Mark {
        text: String,
        caret_utf16: Option<Range<usize>>,
    },
    Commit(String),
    Dismiss,
    DeleteSurrounding {
        before: usize,
        after: usize,
    },
}

impl Intent {
    pub(crate) fn into_event(self) -> ImeEvent {
        match self {
            Intent::Mark { text, caret_utf16 } => ImeEvent::Mark {
                replacing: None,
                text,
                caret: caret_utf16,
            },
            Intent::Commit(text) => ImeEvent::Commit {
                replacing: None,
                text,
            },
            Intent::Dismiss => ImeEvent::Mark {
                replacing: None,
                text: String::new(),
                caret: None,
            },
            Intent::DeleteSurrounding { before, after } => {
                ImeEvent::DeleteSurrounding { before, after }
            }
        }
    }
}

pub(crate) fn intent(event: &egui::ImeEvent, composing: bool) -> Option<Intent> {
    match event {
        #[expect(deprecated)]
        egui::ImeEvent::Enabled | egui::ImeEvent::Disabled => None,
        egui::ImeEvent::DeleteSurrounding {
            before_chars,
            after_chars,
        } => Some(Intent::DeleteSurrounding {
            before: *before_chars,
            after: *after_chars,
        }),
        egui::ImeEvent::Preedit { text, .. } if text.is_empty() => {
            composing.then_some(Intent::Dismiss)
        }
        egui::ImeEvent::Preedit {
            text,
            active_range_chars,
        } => Some(Intent::Mark {
            text: text.clone(),
            caret_utf16: active_range_chars.as_ref().map(|range| {
                ime::char_to_utf16(text, range.start)..ime::char_to_utf16(text, range.end)
            }),
        }),
        egui::ImeEvent::Commit(text) if text.is_empty() => composing.then_some(Intent::Dismiss),
        egui::ImeEvent::Commit(text) => Some(Intent::Commit(text.clone())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preedit(text: &str) -> egui::Event {
        egui::Event::Ime(egui::ImeEvent::Preedit {
            text: text.to_owned(),
            active_range_chars: None,
        })
    }

    #[test]
    fn a_preedit_marks_and_a_commit_commits() {
        let egui::Event::Ime(event) = preedit("にほ") else {
            unreachable!()
        };
        assert_eq!(
            intent(&event, false),
            Some(Intent::Mark {
                text: "にほ".to_owned(),
                caret_utf16: None
            })
        );
        assert_eq!(
            intent(&egui::ImeEvent::Commit("日本".to_owned()), true),
            Some(Intent::Commit("日本".to_owned()))
        );
    }

    #[test]
    fn an_empty_preedit_ends_the_session_and_nothing_else() {
        let egui::Event::Ime(event) = preedit("") else {
            unreachable!()
        };
        assert_eq!(intent(&event, true), Some(Intent::Dismiss));
        assert_eq!(intent(&event, false), None);
    }

    #[test]
    fn delete_surrounding_carries_its_two_counts_through() {
        assert_eq!(
            intent(
                &egui::ImeEvent::DeleteSurrounding {
                    before_chars: 2,
                    after_chars: 1,
                },
                false
            ),
            Some(Intent::DeleteSurrounding {
                before: 2,
                after: 1
            })
        );
    }

    #[test]
    fn the_active_range_is_converted_to_utf16() {
        let event = egui::ImeEvent::Preedit {
            text: "𝄞ab".to_owned(),
            active_range_chars: Some(0..2),
        };
        assert_eq!(
            intent(&event, true),
            Some(Intent::Mark {
                text: "𝄞ab".to_owned(),
                caret_utf16: Some(0..3),
            })
        );
    }
}
