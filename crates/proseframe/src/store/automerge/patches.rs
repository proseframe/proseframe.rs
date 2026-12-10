use crate::store::{ElementId, Entry, Patch, PatchAction};
use automerge::{
    AutoCommit, Patch as AmPatch, PatchAction as AmAction, Prop, ReadDoc, ScalarValue,
};

use crate::store::automerge::convert::{element_id, entry, mark_set, object_id, path, scalar};

type Values = Vec<(Entry, ElementId)>;

pub(crate) fn translate(doc: &AutoCommit, patches: Vec<AmPatch>) -> Vec<Patch> {
    let mut increments: Vec<Option<Values>> = patches
        .iter()
        .enumerate()
        .map(|(k, patch)| match &patch.action {
            AmAction::Increment {
                prop: Prop::Seq(index),
                ..
            } => incremented(doc, &patches[k + 1..], patch, *index),
            _ => None,
        })
        .collect();
    let mut out = Vec::with_capacity(patches.len());
    for (k, patch) in patches.into_iter().enumerate() {
        let incremented = increments[k].take();
        let obj = object_id(&patch.obj);
        let route = path(&patch.path);
        let mut push = |action: PatchAction| {
            out.push(Patch {
                obj: obj.clone(),
                path: route.clone(),
                action,
            })
        };
        match patch.action {
            AmAction::PutMap { key, value, .. } => push(PatchAction::PutMap {
                key,
                value: entry(&value.0, &value.1),
            }),
            AmAction::PutSeq { index, value, .. } => {
                push(PatchAction::DeleteSeq { index, len: 1 });
                push(PatchAction::Insert {
                    index,
                    values: vec![(entry(&value.0, &value.1), element_id(&value.1))],
                });
            }
            AmAction::Insert { index, values } => push(PatchAction::Insert {
                index,
                values: values
                    .iter()
                    .map(|(value, id, _)| (entry(value, id), element_id(id)))
                    .collect(),
            }),
            AmAction::SpliceText {
                index,
                value,
                marks,
            } => push(PatchAction::SpliceText {
                index,
                text: value.make_string(),
                marks: mark_set(marks.as_ref()),
            }),
            AmAction::Increment { prop, .. } | AmAction::Conflict { prop } => match prop {
                Prop::Map(key) => push(PatchAction::Conflict { key }),
                Prop::Seq(index) => {
                    if let Some(values) = incremented {
                        push(PatchAction::DeleteSeq { index, len: 1 });
                        push(PatchAction::Insert { index, values });
                    }
                }
            },
            AmAction::DeleteMap { key } => push(PatchAction::DeleteMap { key }),
            AmAction::DeleteSeq { index, length } => {
                push(PatchAction::DeleteSeq { index, len: length })
            }
            AmAction::Mark { marks } => push(PatchAction::Mark {
                ranges: marks
                    .iter()
                    .map(|m| {
                        let value = match m.value() {
                            ScalarValue::Null => None,
                            v => Some(scalar(v)),
                        };
                        (m.start..m.end, m.name().to_owned(), value)
                    })
                    .collect(),
            }),
        }
    }
    out
}

fn incremented(
    doc: &AutoCommit,
    later: &[AmPatch],
    patch: &AmPatch,
    index: usize,
) -> Option<Values> {
    let mut at = index;
    for p in later.iter().filter(|p| p.obj == patch.obj) {
        match &p.action {
            AmAction::Insert { index, values } if *index <= at => at += values.len(),
            AmAction::DeleteSeq { index, length } if *index <= at => {
                if at < index + length {
                    return None;
                }
                at -= length;
            }
            _ => {}
        }
    }
    let (value, id) = doc.get(&patch.obj, at).ok()??;
    Some(vec![(entry(&value, &id), element_id(&id))])
}
