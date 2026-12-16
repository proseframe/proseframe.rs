use crate::store::At;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::{Mirror, paragraph, spans_problem};
use crate::store::error::StoreError;
use crate::store::ids::{Cursor, ElementId, ObjectId, Side, Version};
use crate::store::memory::MemoryStore;
use crate::store::patch::Patch;
use crate::store::socket::Store;
use crate::store::value::{Element, Entry, Expand, Kind, Map, MarkSet, Scalar, Segment, Value};

pub(super) struct Lcg(u64);

impl Lcg {
    pub(super) fn new(seed: u64) -> Lcg {
        Lcg(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5DEE_CE66_D1CE_4E5B)
    }

    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    pub(super) fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() as usize) % n
        }
    }

    pub(super) fn pick<T: Clone>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())].clone()
    }
}

pub(super) const CHUNKS: [&str; 9] = [
    "a",
    "bc",
    "😀",
    "x😀y",
    "é",
    "e\u{301}",
    "𝔸𝔹",
    "Z",
    "\u{1F469}\u{200D}\u{1F4BB}",
];

pub(super) const NAMES: [&str; 4] = ["bold", "em", "link", "hl"];

pub(super) const PAIRS: [&str; 12] = [
    "pair:0", "pair:1", "pair:2", "pair:3", "pair:4", "pair:5", "pair:6", "pair:7", "pair:8",
    "pair:9", "pair:10", "pair:11",
];

const ROLES: [&str; 2] = ["open", "close"];

pub(super) const EXPANSIONS: [Expand; 4] =
    [Expand::None, Expand::Before, Expand::After, Expand::Both];

pub(super) const KEYS: [&str; 3] = ["a", "b", "sub"];

pub(super) fn scalars() -> [Scalar; 11] {
    [
        Scalar::from("x"),
        Scalar::from("y"),
        Scalar::Int(1),
        Scalar::Int(1 << 40),
        Scalar::Uint(7),
        Scalar::F64(1.5),
        Scalar::Bool(true),
        Scalar::Bytes(vec![1, 2]),
        Scalar::Counter(3),
        Scalar::Timestamp(9),
        Scalar::Null,
    ]
}

#[derive(Clone, Debug)]
pub(super) enum Op {
    Insert(usize, &'static str),
    Delete(usize, usize),
    Block(usize, bool),
    Mark(Range<usize>, usize, Option<Scalar>),
    Pair(usize, usize, usize),
    Put(&'static str, Scalar),
    PutObject(&'static str, Kind),
    PutInside(&'static str, Scalar),
    DeleteKey(&'static str),
    PutAttr(usize, &'static str, Scalar),
    NewList,
    ListInsert(usize, Scalar),
    ListDelete(usize),
    NewField,
    FieldSplice(usize, usize, &'static str),
    Cursor(usize),
    BeginLog,
    TakePatches,
    Commit,
    Abandon,
}

#[derive(Clone, Debug)]
struct Script {
    expand: [Expand; 4],
    ops: Vec<Op>,
    by_the_rule: bool,
}

fn block_map(heading: bool) -> Map {
    let mut map = paragraph();
    if heading {
        map.insert("type".into(), Value::from("heading"));
        let mut attrs = Map::new();
        attrs.insert("level".into(), Value::from(2i64));
        map.insert("attrs".into(), Value::Map(attrs));
        map.insert(
            "parents".into(),
            Value::List(vec![Value::from("blockquote")]),
        );
    }
    map
}

pub(super) fn object(store: &dyn Store, obj: &ObjectId, key: &str, kind: Kind) -> Option<ObjectId> {
    store.get(obj, At::Key(key))?.object_of(kind).cloned()
}

pub(super) fn meta(store: &dyn Store) -> ObjectId {
    store.root("meta").expect("the layout has meta")
}

pub(super) fn field(store: &dyn Store) -> Option<ObjectId> {
    object(store, &objects(store), "field", Kind::Text)
}

fn objects(store: &dyn Store) -> ObjectId {
    store.root("objects").expect("the layout has objects")
}

pub(super) fn rows(store: &dyn Store) -> Option<ObjectId> {
    object(store, &objects(store), "rows", Kind::List)
}

fn attrs(store: &dyn Store, n: usize) -> Option<ObjectId> {
    let marker = store
        .spans()
        .into_iter()
        .filter_map(|s| match s {
            Segment::Block { id, .. } => Some(id),
            Segment::Text { .. } => None,
        })
        .nth(n)?;
    object(store, &marker, "attrs", Kind::Map)
}

pub(super) fn markers(store: &dyn Store) -> usize {
    marker_positions(store).len()
}

pub(super) fn marker_positions(store: &dyn Store) -> Vec<usize> {
    let mut at = 0;
    let mut out = Vec::new();
    for span in store.spans() {
        if matches!(span, Segment::Block { .. }) {
            out.push(at);
        }
        at += span.len();
    }
    out
}

pub(super) fn apply(
    store: &mut dyn Store,
    expand: &[Expand; 4],
    op: &Op,
) -> Result<(), StoreError> {
    match op {
        Op::Insert(pos, text) => store.insert_text(*pos, text).map(drop),
        Op::Delete(pos, len) => store.delete(*pos, *len),
        Op::Block(pos, heading) => store.insert_block(*pos, &block_map(*heading)).map(drop),
        Op::Mark(range, name, value) => {
            store.mark(range.clone(), NAMES[*name], value.clone(), expand[*name])
        }
        Op::Pair(name, at, end) => {
            let token = |store: &mut dyn Store, pos: usize, role: &str| {
                store.mark(
                    pos..pos + 1,
                    PAIRS[*name],
                    Some(Scalar::from(role)),
                    Expand::None,
                )
            };
            if at == end {
                store.insert_text(*at, "\u{fffc}\u{fffc}")?;
                token(store, *at, ROLES[0])?;
                token(store, *at + 1, ROLES[1])
            } else {
                store.insert_text(*end, "\u{fffc}")?;
                token(store, *end, ROLES[1])?;
                store.insert_text(*at, "\u{fffc}")?;
                token(store, *at, ROLES[0])
            }
        }
        Op::Put(key, value) => store.put(&meta(store), key, value.clone()),
        Op::PutObject(key, kind) => store.put_object(&meta(store), key, *kind).map(drop),
        Op::PutInside(key, value) => match object(store, &meta(store), "sub", Kind::Map) {
            Some(sub) => store.put(&sub, key, value.clone()),
            None => Err(StoreError::NoSuchObject("meta.sub".into())),
        },
        Op::DeleteKey(key) => store.delete_key(&meta(store), At::Key(key)),
        Op::PutAttr(n, key, value) => match attrs(store, *n) {
            Some(attrs) => store.put(&attrs, key, value.clone()),
            None => Err(StoreError::NoSuchObject(
                format!("marker {n}'s attrs").into(),
            )),
        },
        Op::NewList => store
            .put_object(&objects(store), "rows", Kind::List)
            .map(drop),
        Op::ListInsert(index, value) => match rows(store) {
            Some(rows) => store.list_insert(&rows, *index, value.clone()).map(drop),
            None => Err(StoreError::NoSuchObject("objects.rows".into())),
        },
        Op::NewField => store.text_object_create(&objects(store), "field").map(drop),
        Op::FieldSplice(at, delete, insert) => match field(store) {
            Some(f) => store.text_object_splice(&f, *at, *delete, insert).map(drop),
            None => Ok(()),
        },
        Op::ListDelete(index) => match rows(store) {
            Some(rows) => store.delete_key(&rows, At::Index(*index)),
            None => Err(StoreError::NoSuchObject("objects.rows".into())),
        },
        Op::Cursor(_) | Op::BeginLog | Op::TakePatches | Op::Commit | Op::Abandon => Ok(()),
    }
}

fn held(store: &dyn Store, obj: &ObjectId, key: &str) -> Option<Scalar> {
    match store.get_all(obj, At::Key(key)).as_slice() {
        [Entry::Scalar(s)] => Some(s.clone()),
        _ => None,
    }
}

pub(super) fn random_op(
    rng: &mut Lcg,
    store: &dyn Store,
    once: Option<(&[Expand; 4], &mut [bool; 4])>,
    transactions: bool,
) -> Option<Op> {
    let len = store.len();
    let op = match rng.below(if transactions { 26 } else { 21 }) {
        0..=5 => Op::Insert(1 + rng.below(len), rng.pick(&CHUNKS)),
        6..=8 if len > 1 => match marker_positions(store).as_slice() {
            [_, rest @ ..] if !rest.is_empty() && rng.below(2) == 0 => {
                let at = rest[rng.below(rest.len())] + rng.below(2);
                let n = 1 + rng.below(3);
                let pos = at.checked_sub(n).filter(|pos| *pos >= 1)?;
                Op::Delete(pos, n)
            }
            _ => {
                let pos = 1 + rng.below(len - 1);
                Op::Delete(pos, 1 + rng.below((len - pos).min(6)))
            }
        },
        9..=10 => Op::Block(1 + rng.below(len), rng.below(3) == 0),
        11..=14 => {
            let name = rng.below(NAMES.len());
            let once =
                once.filter(|(expand, _)| matches!(expand[name], Expand::None | Expand::Both));
            if once.as_ref().is_some_and(|(_, marked)| marked[name]) {
                return None;
            }
            let markers = marker_positions(store);
            let (a, b) = if rng.below(3) == 0 {
                let m = markers[rng.below(markers.len())];
                (m.saturating_sub(rng.below(2)), m + 1)
            } else {
                (rng.below(len), rng.below(len + 1))
            };
            if a == b {
                return None;
            }
            let value = match rng.below(4) {
                0 if once.is_none() => None,
                1 => Some(Scalar::Bool(true)),
                _ => Some(Scalar::from(["x", "y"][rng.below(2)])),
            };
            if let Some((_, marked)) = once {
                marked[name] = true;
            }
            Op::Mark(a.min(b)..a.max(b), name, value)
        }
        15 => Op::Put(rng.pick(&KEYS), rng.pick(&scalars())),
        16 => Op::PutObject("sub", [Kind::Map, Kind::List][rng.below(2)]),
        17 if object(store, &meta(store), "sub", Kind::Map).is_some() => {
            Op::PutInside(rng.pick(&KEYS), rng.pick(&scalars()))
        }
        18 => Op::DeleteKey(rng.pick(&KEYS)),
        19 => Op::PutAttr(
            rng.below(markers(store)),
            rng.pick(&KEYS),
            rng.pick(&scalars()),
        ),
        20 => match rows(store) {
            Some(rows) if rng.below(4) != 0 => {
                let n = store.list_ids(&rows).len();
                if n > 0 && rng.below(3) == 0 {
                    Op::ListDelete(rng.below(n))
                } else {
                    Op::ListInsert(rng.below(n + 1), rng.pick(&scalars()))
                }
            }
            _ => Op::NewList,
        },
        21 => Op::Cursor(rng.below(len + 1)),
        22 => [Op::BeginLog, Op::TakePatches][rng.below(2)].clone(),
        23..=24 => Op::Commit,
        25 => Op::Abandon,
        _ => return None,
    };
    Some(op)
}

fn script(seed: u64, steps: usize) -> Script {
    let mut rng = Lcg::new(seed);
    let expand = [(); 4].map(|_| {
        rng.pick(&[
            EXPANSIONS[0],
            EXPANSIONS[1],
            EXPANSIONS[1],
            EXPANSIONS[2],
            EXPANSIONS[2],
            EXPANSIONS[3],
        ])
    });
    let mut mem = MemoryStore::new();
    super::layout(&mut mem);
    let mut marked_once = [false; 4];
    let mut ops = Vec::with_capacity(steps);
    let mut fields = Lcg::new(seed ^ 0x6669_656c_6474_7874);
    let mut pairs = Lcg::new(seed ^ 0x7061_6972_7320_2020);
    let mut paired = 0;
    let mut main_ops = 0;
    while main_ops < steps {
        if paired < PAIRS.len() / 2 && pairs.below(12) == 0 {
            let len = mem.len();
            let at = 1 + pairs.below(len);
            let end = at + pairs.below((len + 1 - at).min(4));
            let op = Op::Pair(paired, at, end);
            if apply(&mut mem, &expand, &op).is_ok() {
                ops.push(op);
                paired += 1;
            }
        }
        if fields.below(10) == 0 {
            let op = match field(&mem) {
                Some(f) if fields.below(6) != 0 => {
                    let n = mem.text_object_read(&f).map_or(0, |t| t.chars().count());
                    let at = fields.below(n + 1);
                    let delete = fields.below((n - at).min(4) + 1);
                    let insert = if delete > 0 && fields.below(3) == 0 {
                        ""
                    } else {
                        fields.pick(&CHUNKS)
                    };
                    Op::FieldSplice(at, delete, insert)
                }
                _ => Op::NewField,
            };
            if apply(&mut mem, &expand, &op).is_ok() {
                ops.push(op);
            }
        }
        let Some(op) = random_op(&mut rng, &mem, Some((&expand, &mut marked_once)), true) else {
            continue;
        };
        if apply(&mut mem, &expand, &op).is_ok() {
            match op {
                Op::Commit => mem.commit(),
                Op::Abandon => drop(mem.abandon()),
                Op::BeginLog => mem.begin_log(),
                Op::TakePatches => drop(mem.take_patches()),
                _ => {}
            }
            ops.push(op);
            main_ops += 1;
        }
    }
    Script {
        expand,
        ops,
        by_the_rule: false,
    }
}

struct Pair {
    mem: Cursor,
    other: Cursor,
    loose: bool,
    open: bool,
}

struct Log {
    mem: Mirror,
    other: Mirror,
}

enum Stop {
    Invalid,
    Diverged(String),
}

#[derive(Default)]
struct Txn {
    sure: bool,
    maybe: bool,
}

struct Run {
    mem: MemoryStore,
    other: Box<dyn Store>,
    expand: [Expand; 4],
    pairs: Vec<Pair>,
    rows: [Option<Vec<ElementId>>; 2],
    log: Option<Log>,
    txn: Txn,
    versions: (Version, Version),
    deleted: bool,
    given: [Vec<Scalar>; 4],
    paired: Vec<usize>,
    by_the_rule: bool,
}

fn live(store: &dyn Store, cursor: &Cursor) -> bool {
    let Cursor::At(id, _) = cursor else {
        return true;
    };
    match store.position(cursor) {
        Ok(pos) => store.element_at(pos).is_some_and(|(_, at)| at == *id),
        Err(_) => false,
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Piece {
    Marker(Map, MarkSet),
    Text(String, MarkSet),
}

pub(super) fn pieces(store: &dyn Store) -> Vec<Piece> {
    store
        .spans()
        .into_iter()
        .map(|s| match s {
            Segment::Block { map, marks, .. } => Piece::Marker(map, marks),
            Segment::Text { text, marks } => Piece::Text(text, marks),
        })
        .collect()
}

fn diverged<T>(what: String) -> Result<T, Stop> {
    Err(Stop::Diverged(what))
}

pub(super) fn replay(
    before: &Mirror,
    content: &ObjectId,
    patches: &[Patch],
) -> Result<Mirror, String> {
    let mut mirror = before.clone();
    catch_unwind(AssertUnwindSafe(|| {
        for p in patches {
            mirror.apply(content, p);
        }
    }))
    .map_err(|e| {
        e.downcast_ref::<String>()
            .cloned()
            .or_else(|| e.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_else(|| "the replay panicked".to_owned())
    })?;
    Ok(mirror)
}

impl Run {
    fn new(template: &dyn Store, expand: [Expand; 4], by_the_rule: bool) -> Run {
        let mut mem = MemoryStore::new();
        let mut other = template.clone_with_new_actor();
        super::layout(&mut mem);
        super::layout(other.as_mut());
        let versions = (mem.version(), other.version());
        Run {
            mem,
            other,
            expand,
            pairs: Vec::new(),
            rows: [None, None],
            log: None,
            txn: Txn::default(),
            versions,
            deleted: false,
            given: Default::default(),
            paired: Vec::new(),
            by_the_rule,
        }
    }

    fn step(&mut self, op: &Op) -> Result<(), Stop> {
        if matches!(op, Op::NewField | Op::FieldSplice(..))
            && !self.other.capabilities().field_texts
        {
            return Ok(());
        }
        self.before(op);
        match op {
            Op::Cursor(pos) => {
                let mem = self
                    .mem
                    .cursor_at(*pos, Side::After)
                    .map_err(|_| Stop::Invalid)?;
                let other = match self.other.cursor_at(*pos, Side::After) {
                    Ok(c) => c,
                    Err(e) => return diverged(format!("cursor_at({pos}) refused: {e}")),
                };
                if self.pairs.len() == 8 {
                    self.pairs.remove(0);
                }
                self.pairs.push(Pair {
                    mem,
                    other,
                    loose: false,
                    open: true,
                });
            }
            Op::Commit => {
                self.mem.commit();
                self.other.commit();
                self.check_version_moved()?;
            }
            Op::BeginLog => {
                self.mem.begin_log();
                self.other.begin_log();
                if self.log.is_none() {
                    self.log = Some(Log {
                        mem: Mirror::read(&self.mem),
                        other: Mirror::read(self.other.as_ref()),
                    });
                }
            }
            Op::TakePatches => {
                let mem = self.mem.take_patches();
                let other = self.other.take_patches();
                self.check_patches(&mem, &other)?;
            }
            Op::Abandon => self.abandon()?,
            _ => {
                apply(&mut self.mem, &self.expand, op).map_err(|_| Stop::Invalid)?;
                if let Err(e) = apply(self.other.as_mut(), &self.expand, op) {
                    return diverged(format!("the store refused what the memory store took: {e}"));
                }
                self.after(op);
                match op {
                    Op::Insert(pos, text) => self.typed_among_deleted(*pos, text.chars().count()),
                    Op::Block(pos, _) => self.typed_among_deleted(*pos, 1),
                    Op::Pair(_, at, end) if at == end => self.typed_among_deleted(*at, 2),
                    Op::Pair(_, at, end) => {
                        self.typed_among_deleted(*at, 1);
                        self.typed_among_deleted(*end + 1, 1);
                    }
                    Op::Delete(..) => self.deleted = true,
                    _ => {}
                }
            }
        }
        self.compare()
    }

    fn before(&mut self, op: &Op) {
        match op {
            Op::Insert(pos, _) | Op::Block(pos, _) => {
                self.typing_at(*pos);
                self.txn.sure = true;
            }
            Op::Pair(name, at, end) => {
                self.typing_at(*end);
                self.typing_at(*at);
                self.paired.push(*name);
                self.txn.sure = true;
            }
            Op::Delete(pos, len) => {
                for pair in &mut self.pairs {
                    if live(&self.mem, &pair.mem)
                        && self
                            .mem
                            .position(&pair.mem)
                            .is_ok_and(|p| (*pos..pos + len).contains(&p))
                    {
                        pair.open = true;
                    }
                }
                self.txn.sure = true;
            }
            Op::Mark(_, name, value) => {
                self.txn.maybe = true;
                if let Some(v) = value
                    && !self.given[*name].contains(v)
                {
                    self.given[*name].push(v.clone());
                }
            }
            Op::Put(key, value) => self.note_put(&meta(&self.mem), key, value),
            Op::PutInside(key, value) => {
                if let Some(sub) = object(&self.mem, &meta(&self.mem), "sub", Kind::Map) {
                    self.note_put(&sub, key, value);
                }
            }
            Op::PutAttr(n, key, value) => {
                if let Some(attrs) = attrs(&self.mem, *n) {
                    self.note_put(&attrs, key, value);
                }
            }
            Op::DeleteKey(key) => {
                if self.mem.get(&meta(&self.mem), At::Key(key)).is_some() {
                    self.txn.sure = true;
                } else {
                    self.txn.maybe = true;
                }
            }
            Op::PutObject(..)
            | Op::NewList
            | Op::ListInsert(..)
            | Op::ListDelete(_)
            | Op::NewField
            | Op::FieldSplice(..) => {
                self.txn.sure = true;
            }
            Op::Cursor(_) | Op::BeginLog | Op::TakePatches | Op::Commit | Op::Abandon => {}
        }
    }

    fn typing_at(&mut self, pos: usize) {
        for pair in &mut self.pairs {
            if !pair.loose && !live(&self.mem, &pair.mem) && self.mem.position(&pair.mem) == Ok(pos)
            {
                pair.loose = true;
            }
        }
    }

    fn note_put(&mut self, obj: &ObjectId, key: &str, value: &Scalar) {
        if held(&self.mem, obj, key).as_ref() != Some(value) {
            self.txn.sure = true;
        }
    }

    fn after(&mut self, op: &Op) {
        let stores: [&dyn Store; 2] = [&self.mem, self.other.as_ref()];
        for (k, store) in stores.into_iter().enumerate() {
            let expected = &mut self.rows[k];
            match op {
                Op::NewList => *expected = Some(Vec::new()),
                Op::ListInsert(index, _) => {
                    if let (Some(ids), Some(rows)) = (expected.as_mut(), rows(store)) {
                        match store.list_ids(&rows).get(*index) {
                            Some(id) => ids.insert(*index, id.clone()),
                            None => *expected = None,
                        }
                    }
                }
                Op::ListDelete(index) => {
                    if let Some(ids) = expected.as_mut()
                        && *index < ids.len()
                    {
                        ids.remove(*index);
                    }
                }
                _ => {}
            }
        }
    }

    fn typed_among_deleted(&mut self, pos: usize, len: usize) {
        if self.by_the_rule || !self.deleted || pos == 0 || len == 0 {
            return;
        }
        let typed = pos..pos + len;
        let at = |store: &dyn Store, p: usize, name: &str| {
            super::effective(&store.marks_at(p)).get(name).cloned()
        };
        let roles: Vec<Scalar> = ROLES.iter().map(|r| Scalar::from(*r)).collect();
        let names: Vec<(&str, Expand, &[Scalar])> = NAMES
            .iter()
            .enumerate()
            .map(|(k, name)| (*name, self.expand[k], self.given[k].as_slice()))
            .chain(
                self.paired
                    .iter()
                    .map(|&n| (PAIRS[n], Expand::None, roles.as_slice())),
            )
            .collect();
        let mut take = Vec::new();
        for (name, expand, given) in names {
            let mine = at(&self.mem, pos, name);
            let theirs = at(self.other.as_ref(), pos, name);
            if mine == theirs
                || typed.clone().any(|p| {
                    at(&self.mem, p, name) != mine || at(self.other.as_ref(), p, name) != theirs
                })
            {
                continue;
            }
            if theirs.as_ref().is_none_or(|v| given.contains(v)) {
                take.push((name, expand, theirs));
            }
        }
        for (name, expand, value) in take {
            match value {
                None => self.mem.forget_mark(typed.clone(), name),
                Some(v) => {
                    let marked = self.mem.mark(typed.clone(), name, Some(v), expand);
                    debug_assert!(marked.is_ok());
                }
            }
        }
    }

    fn check_version_moved(&mut self) -> Result<(), Stop> {
        let now = (self.mem.version(), self.other.version());
        let moved = (now.0 != self.versions.0, now.1 != self.versions.1);
        let txn = std::mem::take(&mut self.txn);
        for (moved, whose) in [(moved.0, "the memory store's"), (moved.1, "the store's")] {
            if txn.sure && !moved {
                return diverged(format!(
                    "a commit after a change left {whose} version where it was"
                ));
            }
            if !txn.sure && !txn.maybe && moved {
                return diverged(format!("a commit after no change moved {whose} version"));
            }
        }
        self.versions = now;
        for pair in &mut self.pairs {
            pair.open = false;
        }
        Ok(())
    }

    fn abandon(&mut self) -> Result<(), Stop> {
        self.mem.abandon();
        self.other.abandon();
        self.txn = Txn::default();
        self.log = None;
        for pair in &mut self.pairs {
            if pair.open || !live(&self.mem, &pair.mem) {
                pair.loose = true;
            }
            pair.open = false;
        }
        let now = (self.mem.version(), self.other.version());
        if now.1 != self.versions.1 {
            return diverged("an abandoned transaction moved the version".into());
        }
        self.versions = now;
        let stores: [&dyn Store; 2] = [&self.mem, self.other.as_ref()];
        for (k, store) in stores.into_iter().enumerate() {
            self.rows[k] = rows(store).map(|rows| store.list_ids(&rows));
        }
        Ok(())
    }

    fn check_patches(&mut self, mem: &[Patch], other: &[Patch]) -> Result<(), Stop> {
        let Some(log) = self.log.take() else {
            if !other.is_empty() {
                return diverged(format!("patches with nothing logged: {other:#?}"));
            }
            return Ok(());
        };
        let pairs: [(&dyn Store, &Mirror, &[Patch], &str); 2] = [
            (&self.mem, &log.mem, mem, "the memory store's"),
            (self.other.as_ref(), &log.other, other, "the store's"),
        ];
        for (store, before, patches, whose) in pairs {
            let content = store.root("content").expect("the layout has content");
            let mirror = replay(before, &content, patches)
                .or_else(|e| diverged(format!("{whose} patches do not apply: {e}")))?;
            if mirror.reachable() != Mirror::read(store) {
                return diverged(format!(
                    "{whose} patches, applied in order, do not reproduce it: {patches:#?}"
                ));
            }
        }
        Ok(())
    }

    fn compare(&self) -> Result<(), Stop> {
        let mem: &dyn Store = &self.mem;
        let other = self.other.as_ref();
        if let Some(problem) = spans_problem(other) {
            return diverged(problem);
        }
        if other.len() != mem.len() {
            return diverged(format!("len() is {}, not {}", other.len(), mem.len()));
        }
        let (a, b) = (pieces(mem), pieces(other));
        if a != b {
            let at = a
                .iter()
                .zip(&b)
                .position(|(x, y)| x != y)
                .unwrap_or(a.len().min(b.len()));
            return diverged(format!(
                "spans() differ at span {at}: the store reads {:?}, the memory store {:?}",
                b.get(at),
                a.get(at)
            ));
        }
        let len = mem.len();
        for k in [1, 7, 13] {
            let pos = (k * 7919 + len * 31) % len.max(1);
            let (want, got) = (
                super::effective(&mem.marks_at(pos)),
                super::effective(&other.marks_at(pos)),
            );
            if got != want {
                return diverged(format!("marks_at({pos}) is {got:?}, not {want:?}"));
            }
        }
        let ids = other.element_ids(0..len);
        let mut distinct = ids.clone();
        distinct.sort();
        distinct.dedup();
        if ids.len() != len || distinct.len() != len {
            return diverged(format!("element_ids(0..{len}) is not {len} distinct ids"));
        }
        if let Some(pos) = len.checked_sub(1) {
            let pos = (pos * 17) % len;
            match other.element_at(pos) {
                Some((element, id)) if id == ids[pos] => {
                    if let Element::Block(marker) = element
                        && marker.as_element() != id
                    {
                        return diverged(format!("the marker at {pos} has two ids"));
                    }
                }
                got => {
                    return diverged(format!("element_at({pos}) is {got:?}, not {:?}", ids[pos]));
                }
            }
        }
        for (name, obj) in [("meta", meta(mem)), ("objects", objects(mem))] {
            let there = other.root(name).expect("the layout has it");
            let (x, y) = (mem.hydrate(&obj), other.hydrate(&there));
            if x != y {
                return diverged(format!("{name} reads {y:?}, not {x:?}"));
            }
        }
        for (k, store) in [mem, other].into_iter().enumerate() {
            let Some(rows) = rows(store) else { continue };
            let now = store.list_ids(&rows);
            let by_index = (0..=now.len())
                .take_while(|i| store.get(&rows, At::Index(*i)).is_some())
                .count();
            if now.len() != by_index {
                return diverged(format!(
                    "list_ids {now:?} but get reads {by_index} elements by index"
                ));
            }
            if let Some(expected) = &self.rows[k]
                && &now != expected
            {
                return diverged(format!(
                    "list ids {now:?}, not {expected:?}: an element's identity moved"
                ));
            }
        }
        for pair in self.pairs.iter().filter(|p| !p.loose) {
            let want = mem.position(&pair.mem).map_err(|_| Stop::Invalid)?;
            match other.position(&pair.other) {
                Ok(got) if got == want => {}
                got => {
                    return diverged(format!(
                        "the cursor {} resolves to {got:?}, not {want}",
                        pair.other
                    ));
                }
            }
        }
        Ok(())
    }
}

fn first_divergence(template: &dyn Store, script: &Script) -> Result<Option<(usize, String)>, ()> {
    let mut run = Run::new(template, script.expand, script.by_the_rule);
    for (k, op) in script.ops.iter().enumerate() {
        match catch_unwind(AssertUnwindSafe(|| run.step(op))) {
            Ok(Ok(())) => {}
            Ok(Err(Stop::Invalid)) => return Err(()),
            Ok(Err(Stop::Diverged(what))) => return Ok(Some((k, what))),
            Err(_) => return Ok(Some((k, "the store panicked".into()))),
        }
    }
    Ok(None)
}

fn shrink(template: &dyn Store, mut script: Script) -> Script {
    let mut k = 0;
    while k < script.ops.len() {
        let mut shorter = script.clone();
        shorter.ops.remove(k);
        match first_divergence(template, &shorter) {
            Ok(Some((at, _))) => {
                shorter.ops.truncate(at + 1);
                script = shorter;
            }
            _ => k += 1,
        }
    }
    script
}

/// Run `steps`-op scripts for every seed in `seeds` on copies of `store`
/// (a fresh, empty store) beside the in-memory store, and panic with a
/// shrunk script at the first divergence. [`super::all`] runs a CI-sized
/// sweep; an adapter may run a longer one behind `#[ignore]`.
pub fn random_scripts(store: &mut dyn Store, seeds: Range<u64>, steps: usize) {
    run_scripts(store, seeds, steps, false);
}

/// [`random_scripts`] for a store that gives inserted text its marks by
/// the neighbor rule of [`Store::mark`] beside deleted elements too, as
/// the in-memory store does: the text's marks are compared exactly
/// wherever it is typed, where the contract (case 4) would allow a store
/// that places text among deleted elements to differ. For an adapter's
/// own tests, not the shared cases.
pub fn random_scripts_by_the_rule(store: &mut dyn Store, seeds: Range<u64>, steps: usize) {
    run_scripts(store, seeds, steps, true);
}

fn run_scripts(store: &mut dyn Store, seeds: Range<u64>, steps: usize, by_the_rule: bool) {
    let template = store.clone_with_new_actor();
    for seed in seeds {
        let mut script = script(seed, steps);
        script.by_the_rule = by_the_rule;
        if let Ok(Some((at, what))) = first_divergence(template.as_ref(), &script) {
            let op = script.ops[at].clone();
            let small = shrink(
                template.as_ref(),
                Script {
                    ops: script.ops[..=at].to_vec(),
                    ..script
                },
            );
            let why = first_divergence(template.as_ref(), &small)
                .ok()
                .flatten()
                .map_or(what.clone(), |(_, w)| w);
            panic!(
                "seed {seed}: op {at} ({op:?}) parts the store from the memory store: {what}\n\
                 shrunk to {} ops, expansions {:?} for {NAMES:?}, failing with: {why}\n{:#?}",
                small.ops.len(),
                small.expand,
                small.ops
            );
        }
    }
}
