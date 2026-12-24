use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::model::document::Document;
use crate::model::error::Result;
use crate::model::objects::ObjectValue;
use crate::model::range::Range;
use crate::model::schema::AttrValue;
use crate::store::{ElementId, Patch, PatchAction, Scalar};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LetterList {
    pub(crate) id_attr: &'static str,
    pub(crate) object_prefix: &'static str,
    pub(crate) list: &'static str,
    pub(crate) names_every_letter: &'static str,
}

impl LetterList {
    fn object(&self, id: &str) -> String {
        format!("{}{id}", self.object_prefix)
    }
}

pub(crate) fn arrived(
    patches: &[Patch],
    in_content: impl Fn(&Patch) -> bool,
    wanted: impl Fn(&str) -> bool,
    marked_too: bool,
) -> Vec<(usize, String)> {
    let names = |marks: &crate::store::MarkSet| -> Vec<String> {
        marks
            .iter()
            .filter(|(name, value)| !value.is_null() && wanted(name))
            .map(|(name, _)| name.clone())
            .collect()
    };
    let bears = |patch: &Patch| match &patch.action {
        PatchAction::SpliceText { marks, .. } => !names(marks).is_empty(),
        PatchAction::Mark { ranges } => {
            marked_too
                && ranges
                    .iter()
                    .any(|(_, name, v)| v.is_some() && wanted(name))
        }
        _ => false,
    };
    let content = || patches.iter().filter(|patch| in_content(patch));
    let mut arrived: Vec<(usize, String)> = Vec::new();
    let shift = |arrived: &mut Vec<(usize, String)>, from: usize, by: usize| {
        for (at, _) in arrived.iter_mut().filter(|(at, _)| *at >= from) {
            *at += by;
        }
    };
    for patch in content().skip_while(|patch| !bears(patch)) {
        match &patch.action {
            PatchAction::SpliceText { index, text, marks } => {
                let n = text.chars().count();
                shift(&mut arrived, *index, n);
                for name in names(marks) {
                    arrived.extend((*index..*index + n).map(|at| (at, name.clone())));
                }
            }
            PatchAction::Insert { index, values } => shift(&mut arrived, *index, values.len()),
            PatchAction::DeleteSeq { index, len } => {
                arrived.retain(|(at, _)| !(*index..*index + *len).contains(at));
                for (at, _) in arrived.iter_mut().filter(|(at, _)| *at >= *index + *len) {
                    *at -= *len;
                }
            }
            PatchAction::Mark { ranges } if marked_too => {
                for (range, name, value) in ranges {
                    if value.is_some() && wanted(name) {
                        arrived.extend(range.clone().map(|at| (at, name.clone())));
                    }
                }
            }
            _ => {}
        }
    }
    arrived
}

impl Document {
    fn letter_list_of(&self, mark: &str) -> Option<&LetterList> {
        self.schema.mark(mark)?.letters_in.as_ref()
    }

    fn keeps_letter_lists(&self) -> bool {
        self.schema.marks().any(|spec| spec.letters_in.is_some())
    }

    fn listed_mark_at(&self, pos: usize, mark: &str) -> Option<String> {
        match self.store.marks_at(pos).get(mark)? {
            Scalar::Str(id) => Some(id.clone()),
            _ => None,
        }
    }

    pub(crate) fn take_typed_letters_off_lists(&mut self, pos: usize, len: usize) -> Result<()> {
        if len == 0 || !self.keeps_letter_lists() {
            return Ok(());
        }
        let Some(marks) = self.cache.marks_at(pos) else {
            return Ok(());
        };
        let borne: Vec<String> = marks
            .formatting
            .iter()
            .filter(|mark| {
                let Some(lists) = self.letter_list_of(&mark.name) else {
                    return false;
                };
                let object = mark.str_attr(lists.id_attr).map(|id| lists.object(id));
                object.is_some_and(|object| self.names_every_letter(lists, &object))
            })
            .map(|mark| mark.name.clone())
            .collect();
        for mark in borne {
            self.p_mark(Range::new(pos, pos + len), &mark, None)?;
        }
        Ok(())
    }

    fn names_every_letter(&self, lists: &LetterList, object: &str) -> bool {
        let every = self.object_get(&[object, lists.names_every_letter]);
        matches!(every, Some(ObjectValue::Scalar(AttrValue::Bool(true))))
    }

    fn every_letter_listed(&self, mark: &str, id: &str) -> Option<HashSet<String>> {
        let lists = self.letter_list_of(mark)?;
        self.letters_named(lists, &lists.object(id))
    }

    fn letters_named(&self, lists: &LetterList, object: &str) -> Option<HashSet<String>> {
        if !self.names_every_letter(lists, object) {
            return None;
        }
        let items = self.list(&[object, lists.list])?;
        let current = |id: &str| self.aliased(&ElementId::from(id)).to_string();
        Some(
            items
                .iter()
                .filter_map(AttrValue::as_str)
                .flat_map(|id| [id.to_owned(), current(id)])
                .collect(),
        )
    }

    pub(crate) fn list_letters_written_again(&mut self) -> Result<()> {
        if !self.undo.wrote_characters_again() || !self.keeps_letter_lists() {
            return Ok(());
        }
        let mut borne: BTreeSet<(String, String)> = BTreeSet::new();
        let marks: Vec<String> = self
            .schema
            .marks()
            .filter(|spec| spec.letters_in.is_some())
            .map(|spec| spec.name.clone())
            .collect();
        for pos in self.places_written_again() {
            for mark in &marks {
                if let Some(id) = self.listed_mark_at(pos, mark) {
                    borne.insert((mark.clone(), id));
                }
            }
        }
        let steps = self.journal.len();
        for (mark, id) in borne {
            let Some(lists) = self.letter_list_of(&mark) else {
                continue;
            };
            let (object, key) = (lists.object(&id), lists.list);
            let path = [object.as_str(), key];
            let Some(items) = self.list(&path) else {
                continue;
            };
            let named: HashSet<&str> = items.iter().filter_map(AttrValue::as_str).collect();
            let missing: BTreeSet<String> = named
                .iter()
                .map(|id| self.aliased(&ElementId::from(*id)).to_string())
                .filter(|now| !named.contains(now.as_str()))
                .collect();
            let list = self.list_id(&path)?;
            for letter in missing {
                let end = self.store.list_ids(&list).len();
                self.p_list_insert(&list, end, Scalar::Str(letter))?;
            }
        }
        self.journal.truncate(steps);
        Ok(())
    }

    pub(crate) fn note_listed_letters_arrived(&mut self, patches: &[Patch]) {
        if !self.keeps_letter_lists() {
            return;
        }
        let found = arrived(
            patches,
            |patch| patch.obj == self.content,
            |name| self.letter_list_of(name).is_some(),
            true,
        );
        self.listed_letters_arrived = found
            .into_iter()
            .filter_map(|(pos, name)| Some((self.store.element_at(pos)?.1, name)))
            .collect();
    }

    pub(crate) fn take_marks_off_letters_not_listed(&mut self) {
        let arrived = std::mem::take(&mut self.listed_letters_arrived);
        let mut lists: BTreeMap<(String, String), Option<HashSet<String>>> = BTreeMap::new();
        let mut wrong: BTreeMap<usize, (String, Option<String>)> = BTreeMap::new();
        for (letter, mark) in arrived {
            let Ok(Some(pos)) = self.live_position(&letter) else {
                continue;
            };
            let Some(id) = self.listed_mark_at(pos, &mark) else {
                continue;
            };
            let listed = lists
                .entry((mark.clone(), id))
                .or_insert_with_key(|(mark, id)| self.every_letter_listed(mark, id));
            if listed
                .as_ref()
                .is_some_and(|listed| !listed.contains(letter.as_str()))
            {
                let owner = self.object_that_lists(&mark, letter.as_str());
                wrong.insert(pos, (mark, owner));
            }
        }
        if wrong.is_empty() {
            return;
        }
        self.write_aside(|d| {
            for (pos, (mark, owner)) in &wrong {
                let range = Range::new(*pos, *pos + 1);
                d.p_mark(range, mark, owner.clone().map(Scalar::Str))?;
            }
            Ok(())
        });
    }

    fn object_that_lists(&self, mark: &str, letter: &str) -> Option<String> {
        let lists = self.letter_list_of(mark)?;
        self.object_names().into_iter().find_map(|object| {
            let id = object.strip_prefix(lists.object_prefix)?;
            let listed = self.letters_named(lists, &object)?;
            listed.contains(letter).then(|| id.to_owned())
        })
    }
}
