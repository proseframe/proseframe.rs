use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::store::{
    Element, Entry, Kind, ListItem, MarkSet, ObjectId, Patch, PatchAction, PathKey, Scalar, Store,
};

use crate::store::read::{Node, read_objects};
use crate::store::yrs::YrsStore;

pub(super) struct Capture {
    content: Option<ObjectId>,
    seq: Vec<(String, Element, MarkSet)>,
    objects: HashMap<ObjectId, Node>,
    fields: HashMap<ObjectId, Vec<(String, char)>>,
}

impl Capture {
    pub(super) fn read(store: &YrsStore) -> Capture {
        let mut c = Capture {
            content: store.root("content").or_else(|| store.seq_id()),
            seq: store.seq_for_capture(),
            objects: HashMap::new(),
            fields: HashMap::new(),
        };
        let mut keep = |id, node| {
            c.objects.insert(id, node);
        };
        read_objects(store, &ObjectId::root(), Kind::Map, &mut keep);
        let markers: Vec<ObjectId> = c
            .seq
            .iter()
            .filter_map(|(_, e, _)| match e {
                Element::Block(id) => Some(id.clone()),
                Element::Char(_) => None,
            })
            .collect();
        for m in markers {
            read_objects(store, &m, Kind::Map, &mut keep);
        }
        let texts: Vec<ObjectId> = c
            .objects
            .values()
            .filter_map(|node| match node {
                Node::Map(map) => Some(map.values()),
                Node::List(_) => None,
            })
            .flatten()
            .filter_map(|entry| entry.object_of(Kind::Text).cloned())
            .filter(|id| Some(id) != c.content.as_ref())
            .collect();
        for id in texts {
            if let Ok(t) = store.field_ref(&id) {
                let elems = store
                    .field_elems(&t)
                    .into_iter()
                    .map(|(ch, at)| (crate::store::yrs::convert::id_str(&at), ch))
                    .collect();
                c.fields.insert(id, elems);
            }
        }
        c
    }
}

pub(super) type Written = HashMap<ObjectId, HashSet<String>>;

enum Step {
    Removed(usize, usize),
    Inserted(usize, Range<usize>),
}

fn walk<T>(old: &[T], new: &[T], key: impl Fn(&T) -> &str) -> Vec<Step> {
    let old_keys: HashSet<&str> = old.iter().map(&key).collect();
    let new_keys: HashSet<&str> = new.iter().map(&key).collect();
    let mut out = Vec::new();
    let (mut i, mut j, mut at) = (0, 0, 0);
    loop {
        if i < old.len() && !new_keys.contains(key(&old[i])) {
            let start = i;
            while i < old.len() && !new_keys.contains(key(&old[i])) {
                i += 1;
            }
            out.push(Step::Removed(at, i - start));
        } else if j < new.len() && !old_keys.contains(key(&new[j])) {
            let start = j;
            while j < new.len() && !old_keys.contains(key(&new[j])) {
                j += 1;
            }
            out.push(Step::Inserted(at, start..j));
            at += j - start;
        } else if i < old.len() && j < new.len() {
            debug_assert_eq!(key(&old[i]), key(&new[j]));
            i += 1;
            j += 1;
            at += 1;
        } else {
            break;
        }
    }
    out
}

pub(super) fn patches(
    before: &Capture,
    after: &Capture,
    written: &Written,
    path_of: impl Fn(&ObjectId) -> Option<Vec<(ObjectId, PathKey)>>,
) -> Vec<Patch> {
    let mut actions: Vec<(ObjectId, PatchAction)> = Vec::new();

    if let Some(content) = &after.content {
        let mut seq_actions = Vec::new();
        for step in walk(&before.seq, &after.seq, |e| e.0.as_str()) {
            let (at, range) = match step {
                Step::Removed(at, n) => {
                    seq_actions.push(PatchAction::DeleteSeq { index: at, len: n });
                    continue;
                }
                Step::Inserted(at, range) => (at, range),
            };
            {
                let mut p = at;
                let mut k = range.start;
                while k < range.end {
                    match &after.seq[k].1 {
                        Element::Block(id) => {
                            seq_actions.push(PatchAction::Insert {
                                index: p,
                                values: vec![(
                                    Entry::Object(id.clone(), Kind::Map),
                                    id.as_element(),
                                )],
                            });
                            p += 1;
                            k += 1;
                        }
                        Element::Char(_) => {
                            let marks = after.seq[k].2.clone();
                            let mut text = String::new();
                            while k < range.end {
                                match &after.seq[k] {
                                    (_, Element::Char(c), m) if *m == marks => text.push(*c),
                                    _ => break,
                                }
                                k += 1;
                            }
                            let n = text.chars().count();
                            seq_actions.push(PatchAction::SpliceText {
                                index: p,
                                text,
                                marks,
                            });
                            p += n;
                        }
                    }
                }
            }
        }
        let old_marks: HashMap<&str, &MarkSet> = before
            .seq
            .iter()
            .map(|(id, _, m)| (id.as_str(), m))
            .collect();
        let mut ranges: Vec<(Range<usize>, String, Option<Scalar>)> = Vec::new();
        for (p, (id, _, now)) in after.seq.iter().enumerate() {
            let Some(was) = old_marks.get(id.as_str()) else {
                continue;
            };
            if *was == now {
                continue;
            }
            let names: std::collections::BTreeSet<&String> = was.keys().chain(now.keys()).collect();
            for name in names {
                let value = now.get(name).cloned();
                if was.get(name) != value.as_ref() {
                    ranges.push((p..p + 1, name.clone(), value));
                }
            }
        }
        if !ranges.is_empty() {
            seq_actions.push(PatchAction::Mark { ranges });
        }
        for a in seq_actions {
            actions.push((content.clone(), a));
        }
    }

    let mut ids: Vec<&ObjectId> = after.objects.keys().collect();
    ids.sort();
    for id in ids {
        let now = &after.objects[id];
        let was = before.objects.get(id);
        match (was, now) {
            (Some(Node::Map(was)), Node::Map(now)) => {
                let wrote = written.get(id);
                for (k, v) in now {
                    if was.get(k) != Some(v) || wrote.is_some_and(|keys| keys.contains(k)) {
                        actions.push((
                            id.clone(),
                            PatchAction::PutMap {
                                key: k.clone(),
                                value: v.clone(),
                            },
                        ));
                    }
                }
                for k in was.keys() {
                    if !now.contains_key(k) {
                        actions.push((id.clone(), PatchAction::DeleteMap { key: k.clone() }));
                    }
                }
                let mut gone: Vec<&String> = wrote
                    .into_iter()
                    .flatten()
                    .filter(|k| !now.contains_key(*k) && !was.contains_key(*k))
                    .collect();
                gone.sort();
                for k in gone {
                    actions.push((id.clone(), PatchAction::DeleteMap { key: k.clone() }));
                }
            }
            (None, Node::Map(now)) => {
                for (k, v) in now {
                    actions.push((
                        id.clone(),
                        PatchAction::PutMap {
                            key: k.clone(),
                            value: v.clone(),
                        },
                    ));
                }
            }
            (Some(Node::List(was)), Node::List(now)) => {
                let mut list_actions = Vec::new();
                for step in walk(was, now, |item: &ListItem| item.1.as_str()) {
                    list_actions.push(match step {
                        Step::Removed(at, n) => PatchAction::DeleteSeq { index: at, len: n },
                        Step::Inserted(at, range) => PatchAction::Insert {
                            index: at,
                            values: now[range].to_vec(),
                        },
                    });
                }
                for a in list_actions {
                    actions.push((id.clone(), a));
                }
            }
            (None, Node::List(now)) => {
                if !now.is_empty() {
                    actions.push((
                        id.clone(),
                        PatchAction::Insert {
                            index: 0,
                            values: now.clone(),
                        },
                    ));
                }
            }
            (Some(_), _) => {}
        }
    }

    let mut fields: Vec<&ObjectId> = after.fields.keys().collect();
    fields.sort();
    for id in fields {
        let now = &after.fields[id];
        let was = before.fields.get(id).map_or(&[][..], Vec::as_slice);
        for step in walk(was, now, |e: &(String, char)| e.0.as_str()) {
            actions.push((
                id.clone(),
                match step {
                    Step::Removed(at, n) => PatchAction::DeleteSeq { index: at, len: n },
                    Step::Inserted(at, range) => PatchAction::SpliceText {
                        index: at,
                        text: now[range].iter().map(|(_, c)| c).collect(),
                        marks: MarkSet::new(),
                    },
                },
            ));
        }
    }

    actions
        .into_iter()
        .filter_map(|(obj, action)| {
            let path = path_of(&obj)?;
            Some(Patch { obj, path, action })
        })
        .collect()
}
