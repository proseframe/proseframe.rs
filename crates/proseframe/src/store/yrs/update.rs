use std::collections::{HashMap, HashSet};
use std::panic::catch_unwind;
use std::sync::Arc;

use yrs::block::{
    BLOCK_GC_REF_NUMBER, BLOCK_SKIP_REF_NUMBER, HAS_ORIGIN, HAS_PARENT_SUB, HAS_RIGHT_ORIGIN,
    ItemContent,
};
use yrs::encoding::read::{Cursor, Read};
use yrs::types::TypeRef;
use yrs::updates::decoder::{Decode, Decoder, DecoderV1};
use yrs::{Any, ClientID, ID, Update};

use crate::store::StoreError;
use crate::store::read::MAX_NESTING;

pub(super) enum Parent {
    Named(Arc<str>),
    Type(ID),
    FromOrigin,
}

pub(super) struct Item {
    pub origin: Option<ID>,
    pub right_origin: Option<ID>,
    pub parent: Parent,
    pub parent_sub: Option<Arc<str>>,
    pub content: ItemContent,
}

fn clocks_of(content: &ItemContent) -> Option<u32> {
    let clocks = match content {
        ItemContent::Deleted(deleted) => return Some(*deleted),
        ItemContent::String(text) => text.encode_utf16().count(),
        ItemContent::Any(values) => values.len(),
        ItemContent::JSON(values) => values.len(),
        _ => 1,
    };
    u32::try_from(clocks).ok()
}

const MOST_CLOCKS: u32 = 1 << 31;

fn end_of(clock: u32, len: u32) -> Option<u32> {
    clock.checked_add(len).filter(|end| *end < MOST_CLOCKS)
}

pub(super) struct Block {
    pub client: ClientID,
    pub start: u32,
    pub len: u32,
    pub item: Option<Item>,
}

fn read_client(decoder: &mut DecoderV1) -> Option<ClientID> {
    let raw: u64 = decoder.read_var().ok()?;
    (raw >> 53 == 0).then(|| ClientID::new(raw))
}

fn read_id(decoder: &mut DecoderV1) -> Option<ID> {
    let client = read_client(decoder)?;
    let clock: u32 = decoder.read_var().ok()?;
    Some(ID::new(client, clock))
}

pub(super) fn read(bytes: &[u8]) -> Option<Vec<Block>> {
    read_parts(bytes).map(|(blocks, _)| blocks)
}

pub(super) fn decode(bytes: &[u8]) -> crate::store::Result<Update> {
    match catch_unwind(|| Update::decode_v1(bytes)) {
        Ok(Ok(update)) => Ok(update),
        Ok(Err(e)) => Err(StoreError::InvalidData(format!("not a Yjs update: {e}"))),
        Err(_) => Err(StoreError::InvalidData(
            "bytes Yrs could not read: it panicked reading them".into(),
        )),
    }
}

pub(super) fn read_parts(bytes: &[u8]) -> Option<(Vec<Block>, usize)> {
    catch_unwind(|| blocks_and_deletes(bytes)).ok().flatten()
}

fn blocks_and_deletes(bytes: &[u8]) -> Option<(Vec<Block>, usize)> {
    let mut decoder = DecoderV1::new(Cursor::new(bytes));
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let clients: u32 = decoder.read_var().ok()?;
    for _ in 0..clients {
        let n: u32 = decoder.read_var().ok()?;
        let client = read_client(&mut decoder)?;
        if !seen.insert(client) {
            return None;
        }
        let mut clock: u32 = decoder.read_var().ok()?;
        for _ in 0..n {
            let info = decoder.read_info().ok()?;
            let (len, item) = match info {
                BLOCK_SKIP_REF_NUMBER => (decoder.read_var().ok()?, None),
                BLOCK_GC_REF_NUMBER => (decoder.read_len().ok()?, None),
                info => {
                    let origin = match info & HAS_ORIGIN != 0 {
                        true => Some(read_id(&mut decoder)?),
                        false => None,
                    };
                    let right_origin = match info & HAS_RIGHT_ORIGIN != 0 {
                        true => Some(read_id(&mut decoder)?),
                        false => None,
                    };
                    let (parent, parent_sub) = if origin.is_some() || right_origin.is_some() {
                        (Parent::FromOrigin, None)
                    } else {
                        let parent = if decoder.read_parent_info().ok()? {
                            Parent::Named(Arc::from(decoder.read_string().ok()?))
                        } else {
                            Parent::Type(read_id(&mut decoder)?)
                        };
                        let sub = (info & HAS_PARENT_SUB != 0)
                            .then(|| decoder.read_string().map(Arc::from))
                            .transpose()
                            .ok()?;
                        (parent, sub)
                    };
                    let content = ItemContent::decode(&mut decoder, info).ok()?;
                    let len = clocks_of(&content)?;
                    (
                        len,
                        Some(Item {
                            origin,
                            right_origin,
                            parent,
                            parent_sub,
                            content,
                        }),
                    )
                }
            };
            out.push(Block {
                client,
                start: clock,
                len,
                item,
            });
            clock = end_of(clock, len)?;
        }
    }
    let deletes_at = bytes.len() - decoder.read_to_end().ok()?.len();
    let mut decoder = DecoderV1::new(Cursor::new(&bytes[deletes_at..]));
    let deleted: u32 = decoder.read_var().ok()?;
    for _ in 0..deleted {
        read_client(&mut decoder)?;
        let ranges: u32 = decoder.read_var().ok()?;
        for _ in 0..ranges {
            let clock: u32 = decoder.read_var().ok()?;
            let len: u32 = decoder.read_var().ok()?;
            end_of(clock, len)?;
        }
    }
    Some((out, deletes_at))
}

#[derive(Clone)]
enum Holder {
    Type {
        kind: TypeRef,
        sub: Option<Arc<str>>,
        parent: Option<usize>,
    },
    Unknown,
}

const ROOT_NAME: &str = super::ROOT_NAME;

pub(super) struct BlockIndex<'a> {
    blocks: &'a [Block],
    by_client: HashMap<ClientID, Vec<usize>>,
}

impl<'a> BlockIndex<'a> {
    pub(super) fn new(blocks: &'a [Block]) -> BlockIndex<'a> {
        let mut by_client: HashMap<ClientID, Vec<usize>> = HashMap::new();
        for (k, b) in blocks.iter().enumerate() {
            by_client.entry(b.client).or_default().push(k);
        }
        BlockIndex { blocks, by_client }
    }

    pub(super) fn find(&self, id: &ID) -> Option<usize> {
        let list = self.by_client.get(&id.client)?;
        let blocks = self.blocks;
        let at = list.partition_point(|&k| blocks[k].start + blocks[k].len <= id.clock);
        let k = *list.get(at)?;
        (blocks[k].start <= id.clock).then_some(k)
    }
}

pub(super) fn check_shape(blocks: &[Block]) -> Result<(), String> {
    let json =
        |b: &&Block| matches!(&b.item, Some(item) if matches!(item.content, ItemContent::JSON(_)));
    if let Some(b) = blocks.iter().find(json) {
        let at = ID::new(b.client, b.start);
        return Err(format!(
            "item {at} is of a kind Yrs does not write back as it read it"
        ));
    }
    let index = BlockIndex::new(blocks);
    let mut holders: Vec<Option<Holder>> = vec![None; blocks.len()];
    let mut on_chain = vec![false; blocks.len()];
    for start in 0..blocks.len() {
        let mut chain = Vec::new();
        let mut k = start;
        let holder = loop {
            if let Some(h) = &holders[k] {
                break h.clone();
            }
            let Some(item) = &blocks[k].item else {
                break Holder::Unknown;
            };
            match &item.parent {
                Parent::Named(name) if **name == *ROOT_NAME => {
                    break Holder::Type {
                        kind: TypeRef::Map,
                        sub: item.parent_sub.clone(),
                        parent: None,
                    };
                }
                Parent::Named(_) => break Holder::Unknown,
                Parent::Type(id) => {
                    let Some(p) = index.find(id) else {
                        break Holder::Unknown;
                    };
                    match blocks[p].item.as_ref().map(|i| &i.content) {
                        Some(ItemContent::Type(branch)) if blocks[p].start == id.clock => {
                            break Holder::Type {
                                kind: branch.type_ref().clone(),
                                sub: item.parent_sub.clone(),
                                parent: Some(p),
                            };
                        }
                        _ => return Err(format!("an item's parent {id} is not a type")),
                    }
                }
                Parent::FromOrigin => {
                    let next = item
                        .origin
                        .or(item.right_origin)
                        .and_then(|id| index.find(&id));
                    let Some(next) = next else {
                        break Holder::Unknown;
                    };
                    on_chain[k] = true;
                    chain.push(k);
                    if on_chain[next] {
                        return Err("an item's origins lead round in a circle".into());
                    }
                    k = next;
                }
            }
        };
        holders[k] = Some(holder.clone());
        for c in chain {
            on_chain[c] = false;
            holders[c] = Some(holder.clone());
        }
    }
    for (b, holder) in blocks.iter().zip(&holders) {
        let (Some(item), Some(Holder::Type { kind, sub, .. })) = (&b.item, holder) else {
            continue;
        };
        fits(kind, sub.is_some(), &item.content)
            .map_err(|why| format!("item {} {why}", ID::new(b.client, b.start)))?;
    }
    check_nesting(blocks, &holders)
}

fn check_nesting(blocks: &[Block], holders: &[Option<Holder>]) -> Result<(), String> {
    let mut levels: Vec<Option<usize>> = vec![None; blocks.len()];
    for start in 0..blocks.len() {
        let mut path = Vec::new();
        let mut k = start;
        let mut level = loop {
            if let Some(level) = levels[k] {
                break level;
            }
            match &holders[k] {
                Some(Holder::Type {
                    parent: Some(p), ..
                }) => {
                    if path.len() > blocks.len() {
                        return Err("items' parents lead round in a circle".into());
                    }
                    path.push(k);
                    k = *p;
                }
                _ => {
                    levels[k] = Some(0);
                    break 0;
                }
            }
        };
        while let Some(b) = path.pop() {
            level += 1;
            levels[b] = Some(level);
        }
    }
    for (b, level) in blocks.iter().zip(&levels) {
        let holds_type = matches!(
            b.item.as_ref().map(|i| &i.content),
            Some(ItemContent::Type(_))
        );
        if holds_type && level.is_some_and(|l| l + 1 > MAX_NESTING) {
            return Err(format!(
                "types nested more than {MAX_NESTING} deep (item {})",
                ID::new(b.client, b.start)
            ));
        }
    }
    Ok(())
}

fn fits(t: &TypeRef, keyed: bool, content: &ItemContent) -> Result<(), &'static str> {
    match content {
        ItemContent::Deleted(_) => return Ok(()),
        ItemContent::Embed(Any::String(_)) => {
            return Err("is a string embedded as an object, which reads the same as text");
        }
        _ => {}
    }
    match t {
        TypeRef::Map | TypeRef::XmlHook if !keyed => Err("is a list element in a map"),
        TypeRef::Array if keyed => Err("is a keyed entry in an array"),
        TypeRef::Array | TypeRef::XmlFragment | TypeRef::XmlElement(_)
            if !keyed
                && matches!(
                    content,
                    ItemContent::String(_) | ItemContent::Format(..) | ItemContent::Embed(_)
                ) =>
        {
            Err("is text, a format or an embed outside a text")
        }
        TypeRef::Text | TypeRef::XmlText
            if !keyed
                && !matches!(
                    content,
                    ItemContent::String(_)
                        | ItemContent::Format(..)
                        | ItemContent::Embed(_)
                        | ItemContent::Type(_)
                ) =>
        {
            Err("is a value that is no element of a text")
        }
        _ if keyed
            && matches!(
                content,
                ItemContent::String(_) | ItemContent::Format(..) | ItemContent::Embed(_)
            ) =>
        {
            Err("is text, a format or an embed under a key")
        }
        _ => Ok(()),
    }
}
