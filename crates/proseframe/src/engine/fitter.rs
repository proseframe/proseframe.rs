use crate::model::{Block, BlockContent, Schema};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Level {
    Container(String),
    List(String),
    Item(String),
}

impl Level {
    fn compatible(&self, other: &Level) -> bool {
        matches!(self, Level::List(_)) == matches!(other, Level::List(_))
    }

    fn same_type(&self, other: &Level) -> bool {
        match (self, other) {
            (Level::Item(_), Level::Item(_)) => true,
            _ => self == other,
        }
    }

    fn holds(&self, child: &Level) -> bool {
        matches!(self, Level::List(_)) == matches!(child, Level::Item(_))
    }
}

fn levels(schema: &Schema, chain: &[String]) -> Vec<Level> {
    let mut out = Vec::new();
    for name in chain {
        out.extend(own_levels(schema, name));
        if !is_owner(schema, name) {
            out.push(Level::Container(name.clone()));
        }
    }
    out
}

fn own_levels(schema: &Schema, name: &str) -> Vec<Level> {
    if !is_owner(schema, name) {
        return Vec::new();
    }
    let mut out = Vec::new();
    if crate::engine::blocks::is_list_item_name(schema, name) {
        out.push(Level::List(name.to_owned()));
    }
    out.push(Level::Item(name.to_owned()));
    out
}

fn is_owner(schema: &Schema, name: &str) -> bool {
    schema
        .parent_spec(name)
        .is_some_and(|spec| spec.can_be_parent && spec.content != BlockContent::Container)
}

pub(crate) fn retypes_to(schema: &Schema, block: &Block, kind: &str) -> bool {
    let mut item = Block::new(kind);
    item.attrs = block.attrs.clone();
    item.attrs
        .retain(|key, _| crate::model::tables::cell_attr_spec(key).is_none());
    schema.validate_block(&item).is_ok()
}

fn chain_of(open: &[Level]) -> Vec<String> {
    open.iter()
        .filter_map(|level| match level {
            Level::Container(name) | Level::Item(name) => Some(name.clone()),
            Level::List(_) => None,
        })
        .collect()
}

pub(crate) struct Frontier {
    open: Vec<Level>,
    path: Vec<(Level, Option<usize>)>,
    table: Option<(String, Vec<String>)>,
}

impl Frontier {
    pub(crate) fn after_merge(
        schema: &Schema,
        chain: &[String],
        kind: Option<&str>,
        first: &[String],
        first_kind: Option<&str>,
        adopted: bool,
    ) -> Frontier {
        let mut open = levels(schema, chain);
        open.extend(
            kind.map(|kind| own_levels(schema, kind))
                .unwrap_or_default(),
        );
        let mut path: Vec<(Level, Option<usize>)> = levels(schema, first)
            .into_iter()
            .chain(
                first_kind
                    .map(|kind| own_levels(schema, kind))
                    .unwrap_or_default(),
            )
            .map(|level| (level, None))
            .collect();
        if adopted {
            for ((level, at), (i, node)) in path.iter_mut().rev().zip(open.iter().enumerate().rev())
            {
                if level != node {
                    break;
                }
                *at = Some(i);
            }
        }
        Frontier {
            open,
            path,
            table: None,
        }
    }

    pub(crate) fn after_closed(
        schema: &Schema,
        chain: &[String],
        first: &[String],
        placed: usize,
    ) -> Frontier {
        let open = levels(schema, chain);
        let mut path: Vec<(Level, Option<usize>)> = levels(schema, first)
            .into_iter()
            .map(|level| (level, None))
            .collect();
        let base = open.len() - placed;
        for (i, (_, at)) in path.iter_mut().take(placed).enumerate() {
            *at = Some(base + i);
        }
        Frontier {
            open,
            path,
            table: None,
        }
    }

    pub(crate) fn stands_beside(&mut self, table: &str, chain: &[String]) {
        self.table = Some((table.to_owned(), chain.to_vec()));
    }

    pub(crate) fn place(
        &mut self,
        schema: &Schema,
        mut block: Block,
        table_level: Option<usize>,
    ) -> Block {
        if let Some(at) = table_level {
            let id = block.cell_table().unwrap_or_default().to_owned();
            let outside = match &self.table {
                Some((table, chain)) if *table == id => chain.clone(),
                _ => {
                    let chain = self.place_chain(schema, &block.parents[..at], None);
                    self.table = Some((id, chain.clone()));
                    chain
                }
            };
            block.parents.splice(..at, outside);
            return block;
        }
        self.table = None;
        let kind = block.type_name.clone();
        let list = own_levels(schema, &kind)
            .into_iter()
            .find(|level| matches!(level, Level::List(_)));
        block.parents = self.place_chain(schema, &block.parents, list.as_ref());
        if list.is_some()
            && let Some(Level::List(kind)) = self.open.last().cloned()
            && kind != block.type_name
        {
            if retypes_to(schema, &block, &kind) {
                block.type_name = kind;
            } else {
                let top = self.open.len() - 1;
                self.close_to(top);
                self.open.push(Level::List(block.type_name.clone()));
                if let Some(entry) = self.path.last_mut() {
                    entry.1 = Some(top);
                }
            }
        }
        if is_owner(schema, &block.type_name) {
            let at = self.open.len();
            self.open.push(Level::Item(block.type_name.clone()));
            self.path.push((Level::Item(kind), Some(at)));
        }
        block
    }

    fn place_chain(
        &mut self,
        schema: &Schema,
        chain: &[String],
        list: Option<&Level>,
    ) -> Vec<String> {
        let mut next = levels(schema, chain);
        next.extend(list.cloned());
        let shared = self
            .path
            .iter()
            .zip(&next)
            .take_while(|((level, _), wanted)| level == *wanted)
            .count();
        let ended: Vec<(Level, Option<usize>)> = self.path.drain(shared..).rev().collect();
        for (level, at) in ended {
            match at {
                Some(i) => self.close_to(i),
                None => self.close_unplaced(&level),
            }
        }
        for level in &next[shared..] {
            let at = self.open_level(level);
            self.path.push((level.clone(), Some(at)));
        }
        if list.is_some() {
            if let Some(level) = list
                && !matches!(self.open.last(), Some(Level::List(_)))
            {
                let at = self.open_level(level);
                if let Some(entry) = self.path.last_mut() {
                    entry.1 = Some(at);
                }
            }
            return chain_of(&self.open);
        }
        while matches!(self.open.last(), Some(Level::List(_))) {
            self.close_to(self.open.len() - 1);
        }
        chain_of(&self.open)
    }

    fn close_unplaced(&mut self, level: &Level) {
        for d in (0..self.open.len()).rev() {
            if self.open[d].compatible(level) {
                let keep = if self.open[d].same_type(level) {
                    d
                } else {
                    d + 1
                };
                self.close_to(keep);
                return;
            }
            if self.open[d].holds(level) {
                self.close_to(d + 1);
                return;
            }
        }
        self.close_to(0);
    }

    fn open_level(&mut self, level: &Level) -> usize {
        match level {
            Level::Item(name) => {
                if !matches!(self.open.last(), Some(Level::List(_))) {
                    self.open.push(Level::List(name.clone()));
                }
            }
            Level::Container(_) | Level::List(_) => {
                while self.open.last().is_some_and(|top| !top.holds(level)) {
                    self.close_to(self.open.len() - 1);
                }
            }
        }
        let level = match (level, self.open.last()) {
            (Level::Item(_), Some(Level::List(kind))) => Level::Item(kind.clone()),
            _ => level.clone(),
        };
        self.open.push(level);
        self.open.len() - 1
    }

    fn close_to(&mut self, len: usize) {
        self.open.truncate(len);
        for (_, at) in &mut self.path {
            if at.is_some_and(|i| i >= len) {
                *at = None;
            }
        }
    }
}
