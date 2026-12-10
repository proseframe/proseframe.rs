#![allow(clippy::missing_panics_doc)]

use crate::store::At;
use std::ops::Range;

use super::differential::{
    CHUNKS, EXPANSIONS, KEYS, Lcg, NAMES, Op, PAIRS, apply, marker_positions, markers, meta,
    object, pieces, replay, rows, scalars,
};
use super::{Mirror, Replicas};
use crate::store::ids::ElementId;
use crate::store::patch::{Patch, PatchAction};
use crate::store::socket::Store;
use crate::store::value::{Expand, Kind, Scalar};

fn edit(rng: &mut Lcg, store: &dyn Store) -> Op {
    loop {
        let len = store.len();
        let op = match rng.below(20) {
            0..=5 => Op::Insert(1 + rng.below(len), rng.pick(&CHUNKS)),
            6..=8 if len > 1 => match marker_positions(store).as_slice() {
                [_, rest @ ..] if !rest.is_empty() && rng.below(2) == 0 => {
                    let at = rest[rng.below(rest.len())] + rng.below(2);
                    let n = 1 + rng.below(3);
                    match at.checked_sub(n) {
                        Some(pos) if pos >= 1 => Op::Delete(pos, n),
                        _ => continue,
                    }
                }
                _ => {
                    let pos = 1 + rng.below(len - 1);
                    Op::Delete(pos, 1 + rng.below((len - pos).min(6)))
                }
            },
            9..=10 => Op::Block(1 + rng.below(len), rng.below(3) == 0),
            11..=13 => {
                let (a, b) = (rng.below(len), rng.below(len + 1));
                if a == b {
                    continue;
                }
                let value = match rng.below(4) {
                    0 => None,
                    1 => Some(Scalar::Bool(true)),
                    _ => Some(Scalar::from(["x", "y"][rng.below(2)])),
                };
                Op::Mark(a.min(b)..a.max(b), rng.below(NAMES.len()), value)
            }
            14 => Op::Put(rng.pick(&KEYS), rng.pick(&scalars())),
            15 => Op::PutObject("sub", [Kind::Map, Kind::List][rng.below(2)]),
            16 if object(store, &meta(store), "sub", Kind::Map).is_some() => {
                Op::PutInside(rng.pick(&KEYS), rng.pick(&scalars()))
            }
            17 => Op::PutAttr(
                rng.below(markers(store)),
                rng.pick(&KEYS),
                rng.pick(&scalars()),
            ),
            18 => match rows(store) {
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
            19 => Op::DeleteKey(rng.pick(&KEYS)),
            _ => continue,
        };
        return op;
    }
}

#[derive(Debug, PartialEq)]
struct Reads {
    mirror: Mirror,
    ids: Vec<ElementId>,
    rows: Vec<ElementId>,
}

fn reads(store: &dyn Store) -> Reads {
    Reads {
        mirror: Mirror::read(store),
        ids: store.element_ids(0..store.len()),
        rows: rows(store).map(|r| store.list_ids(&r)).unwrap_or_default(),
    }
}

fn resolved(store: &dyn Store, patches: Vec<Patch>) -> Vec<Patch> {
    patches
        .into_iter()
        .map(|p| match &p.action {
            PatchAction::Conflict { key } => match store.get(&p.obj, At::Key(key)) {
                Some(value) => Patch {
                    action: PatchAction::PutMap {
                        key: key.clone(),
                        value,
                    },
                    ..p
                },
                None => Patch {
                    action: PatchAction::DeleteMap { key: key.clone() },
                    ..p
                },
            },
            _ => p,
        })
        .collect()
}

fn merge_and_check(dst: &mut dyn Store, src: &mut dyn Store, log: bool, what: &dyn Fn() -> String) {
    let before = log.then(|| {
        dst.begin_log();
        Mirror::read(dst)
    });
    dst.merge(src)
        .unwrap_or_else(|e| panic!("merge refused: {e}\n{}", what()));
    if let Some(before) = before {
        let taken = dst.take_patches();
        let patches = resolved(dst, taken);
        let reset = matches!(
            patches.as_slice(),
            [Patch {
                action: PatchAction::Reset,
                ..
            }]
        );
        if !reset {
            let content = dst.root("content").expect("the layout has content");
            let replayed = replay(&before, &content, &patches)
                .unwrap_or_else(|e| panic!("the merge's patches do not apply: {e}\n{}", what()));
            let truth = Mirror::read(dst);
            assert!(
                replayed.reachable() == truth,
                "the merge's patches do not reproduce the store\npatches: {patches:#?}\n\
                 replayed: {:#?}\ntruth: {truth:#?}\n{}",
                replayed.reachable(),
                what()
            );
        }
    }
    let now = reads(dst);
    let fresh = reads(dst.clone_with_new_actor().as_ref());
    assert!(
        now == fresh,
        "after a merge the store reads otherwise than a fresh copy of it\n\
         store: {now:#?}\nfresh: {fresh:#?}\n{}",
        what()
    );
    super::check_spans(dst);
}

/// Run `seeds`, `steps` rounds each: a few edits on one replica, a
/// commit, and now and then a merge between two replicas or all of them.
pub fn random_merges(store: &mut dyn Store, seeds: Range<u64>, steps: usize) {
    if !store.capabilities().merge {
        return;
    }
    for seed in seeds {
        let mut rng = Lcg::new(seed ^ 0x6d65_7267_6573);
        let expand: [Expand; 4] = [(); 4].map(|_| rng.pick(&EXPANSIONS));
        let mut first = store.clone_with_new_actor();
        super::layout(first.as_mut());
        let second = first.fork().expect("a store that merges forks");
        let third = first.fork().expect("a store that merges forks");
        let mut replicas: Vec<Box<dyn Store>> = vec![first, second, third];
        let mut history: Vec<String> = Vec::new();
        let mut pairs = Lcg::new(seed ^ 0x7061_6972_7320_2020);
        let per_replica = PAIRS.len() / 3;
        let mut paired = [0usize; 3];
        for step in 0..steps {
            let at = rng.below(3);
            for _ in 0..1 + rng.below(4) {
                let op = edit(&mut rng, replicas[at].as_ref());
                if apply(replicas[at].as_mut(), &expand, &op).is_ok() {
                    history.push(format!("{step}: replica {at}: {op:?}"));
                }
            }
            if paired[at] < per_replica && pairs.below(4) == 0 {
                let len = replicas[at].len();
                let start = 1 + pairs.below(len);
                let end = start + pairs.below((len + 1 - start).min(4));
                let op = Op::Pair(at * per_replica + paired[at], start, end);
                if apply(replicas[at].as_mut(), &expand, &op).is_ok() {
                    history.push(format!("{step}: replica {at}: {op:?}"));
                    paired[at] += 1;
                }
            }
            replicas[at].commit();
            let seen = |history: &[String]| {
                let text = format!("seed {seed}, expand {expand:?}\n{}", history.join("\n"));
                move || text.clone()
            };
            match rng.below(6) {
                0..=2 => {
                    let dst = rng.below(3);
                    let src = (dst + 1 + rng.below(2)) % 3;
                    let log = rng.below(3) != 0;
                    history.push(format!("{step}: merge {src} into {dst} (log {log})"));
                    let what = seen(&history);
                    let (d, s) = pair(&mut replicas, dst, src);
                    merge_and_check(d, s, log, &what);
                }
                3 => {
                    history.push(format!("{step}: merge all"));
                    let what = seen(&history);
                    for (dst, src) in [(0, 1), (0, 2), (1, 0), (2, 0)] {
                        let (d, s) = pair(&mut replicas, dst, src);
                        merge_and_check(d, s, rng.below(2) == 0, &what);
                    }
                    let want = (pieces(replicas[0].as_ref()), reads(replicas[0].as_ref()));
                    for r in &replicas[1..] {
                        let got = (pieces(r.as_ref()), reads(r.as_ref()));
                        assert!(
                            got == want,
                            "replicas merged both ways read differently\n{}",
                            what()
                        );
                    }
                }
                _ => {}
            }
        }
    }
}

fn pair(
    replicas: &mut [Box<dyn Store>],
    dst: usize,
    src: usize,
) -> (&mut dyn Store, &mut dyn Store) {
    assert_ne!(dst, src);
    if dst < src {
        let (a, b) = replicas.split_at_mut(src);
        (a[dst].as_mut(), b[0].as_mut())
    } else {
        let (a, b) = replicas.split_at_mut(dst);
        (b[0].as_mut(), a[src].as_mut())
    }
}
