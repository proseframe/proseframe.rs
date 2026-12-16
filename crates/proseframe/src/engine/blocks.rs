use crate::model::schema::AttrValue;
use crate::model::tables::{CELL_ATTRS, is_cell_attr};
use crate::model::{
    Alignment, BackspaceAtStart, Block, BlockContent, BlockSpec, Enter, EnterOnEmpty, ListStyle,
    Schema, TextDirection, builtin,
};

pub(crate) fn keep_cell(schema: &Schema, touched: &Block, mut next: Block) -> Block {
    next.attrs.retain(|key, _| !is_cell_attr(key));
    let Some(container) = schema.table_container(touched) else {
        return next;
    };
    if !next
        .parents
        .iter()
        .any(|name| schema.parent_spec(name).is_some_and(|spec| spec.table))
    {
        let upto = touched
            .parents
            .iter()
            .position(|name| name == container)
            .map_or(0, |i| i + 1);
        let mut parents = touched.parents[..upto].to_vec();
        parents.extend(next.parents.iter().cloned());
        next.parents = parents;
    }
    for key in CELL_ATTRS {
        if let Some(value) = touched.attr(key) {
            next.attrs.insert(key.to_owned(), value.clone());
        }
    }
    next
}

pub(crate) fn takes_attr(schema: &Schema, block: &Block, key: &str, value: &AttrValue) -> bool {
    spec(schema, block)
        .and_then(|spec| spec.attr_spec(key))
        .is_some_and(|attr| attr.check(value).is_ok())
}

pub(crate) fn takes_alignment(schema: &Schema, block: &Block) -> bool {
    spec(schema, block).is_some_and(|spec| spec.attr_spec(builtin::ALIGN).is_some())
}

pub(crate) fn aligned(block: &Block, alignment: Alignment) -> Block {
    let mut next = block.clone();
    match alignment {
        Alignment::Start => next.attrs.remove(builtin::ALIGN),
        other => next.attrs.insert(builtin::ALIGN.to_owned(), other.into()),
    };
    next
}

pub(crate) fn takes_direction(schema: &Schema, block: &Block) -> bool {
    spec(schema, block).is_some_and(|spec| spec.attr_spec(builtin::DIR).is_some())
}

pub(crate) fn directed(block: &Block, direction: TextDirection) -> Block {
    let mut next = block.clone();
    match direction {
        TextDirection::Auto => next.attrs.remove(builtin::DIR),
        other => next.attrs.insert(builtin::DIR.to_owned(), other.into()),
    };
    next
}

fn keeping_paragraph_attrs(schema: &Schema, touched: &Block, mut next: Block) -> Block {
    for key in [
        builtin::ALIGN,
        builtin::LANG,
        builtin::DIR,
        builtin::TAB_STOPS,
        builtin::HANGING_INDENT,
    ] {
        if next.attrs.contains_key(key) {
            continue;
        }
        if let Some(value) = touched.attr(key)
            && takes_attr(schema, &next, key, value)
        {
            next.attrs.insert(key.to_owned(), value.clone());
        }
    }
    next
}

pub(crate) fn retyped(schema: &Schema, touched: &Block, next: Block) -> Block {
    keeping_paragraph_attrs(schema, touched, keep_cell(schema, touched, next))
}

pub(crate) fn continuation(block: &Block) -> Block {
    let mut next = block.clone();
    next.attrs.remove(builtin::START);
    next.attrs.remove(builtin::CONTINUE);
    if next.is_cell() {
        next.attrs.remove(crate::model::ROWSPAN_ATTR);
        next.attrs.remove(crate::model::COLSPAN_ATTR);
    }
    next
}

pub(crate) fn spec<'a>(schema: &'a Schema, block: &Block) -> Option<&'a BlockSpec> {
    schema.block(&block.type_name)
}

pub(crate) fn default_block(schema: &Schema) -> Block {
    Block::new(schema.default_block_name())
}

pub(crate) fn lifted(schema: &Schema, block: &Block) -> Block {
    if block
        .parents
        .last()
        .is_some_and(|name| schema.parent_spec(name).is_some_and(|spec| spec.table))
    {
        return block.clone();
    }
    let innermost_is_item = block
        .parents
        .last()
        .is_some_and(|name| is_list_item_name(schema, name));
    if is_list_item(schema, block) && !innermost_is_item {
        let mut lifted = default_block(schema);
        lifted.parents = block.parents.clone();
        return lifted;
    }
    if block.parents.is_empty() {
        return default_block(schema);
    }
    if block
        .parents
        .last()
        .is_some_and(|name| schema.parent_spec(name).is_some_and(|spec| spec.isolating))
    {
        return block.clone();
    }
    let mut lifted = block.clone();
    let left = lifted.parents.pop();
    if let Some(outer) = left.filter(|name| is_list_item(schema, block) && *name != block.type_name)
    {
        lifted.type_name = outer;
        lifted.attrs.clear();
    }
    lifted
}

pub(crate) fn applied(schema: &Schema, touched: &Block, wanted: &Block) -> Block {
    let mut next = wanted.clone();
    next.parents = touched.parents.clone();
    if !wanted.parents.is_empty() && !touched.parents.ends_with(&wanted.parents) {
        next.parents.extend(wanted.parents.iter().cloned());
    }
    keep_cell(schema, touched, next)
}

pub(crate) fn is_already(schema: &Schema, touched: &Block, wanted: &Block) -> bool {
    if !wanted.parents.is_empty() {
        return touched.parents.ends_with(&wanted.parents);
    }
    if !wanted.type_name.is_empty() && touched.type_name != wanted.type_name {
        return false;
    }
    let spec = spec(schema, touched);
    wanted.attrs.iter().all(|(key, value)| {
        let stored = touched.attr(key).cloned().or_else(|| {
            spec.and_then(|spec| spec.attr_spec(key))
                .and_then(|attr| attr.default.clone())
        });
        stored.as_ref() == Some(value)
    })
}

pub(crate) fn toggled_on(schema: &Schema, touched: &Block, wanted: &Block) -> Block {
    if wanted.parents.is_empty() {
        return applied(schema, touched, wanted);
    }
    let mut next = if touched.type_name == schema.default_block_name() {
        wanted.clone()
    } else {
        touched.clone()
    };
    next.parents = touched.parents.clone();
    if !touched.parents.ends_with(&wanted.parents) {
        next.parents.extend(wanted.parents.iter().cloned());
    }
    keep_cell(schema, touched, next)
}

pub(crate) fn toggled_off(schema: &Schema, touched: &Block, wanted: &Block) -> Block {
    if wanted.parents.is_empty() {
        let mut next = default_block(schema);
        next.parents = touched.parents.clone();
        return keep_cell(schema, touched, next);
    }
    let mut next = touched.clone();
    next.parents
        .truncate(touched.parents.len().saturating_sub(wanted.parents.len()));
    next
}

pub(crate) fn is_atom(schema: &Schema, block: &Block) -> bool {
    spec(schema, block).is_some_and(|spec| spec.content == BlockContent::Atom)
}

pub(crate) fn list_style(schema: &Schema, block: &Block) -> Option<ListStyle> {
    spec(schema, block).and_then(|spec| spec.list)
}

pub(crate) fn is_list_item(schema: &Schema, block: &Block) -> bool {
    list_style(schema, block).is_some()
}

pub(crate) fn is_list_item_name(schema: &Schema, name: &str) -> bool {
    list_style_name(schema, name).is_some()
}

pub(crate) fn list_style_name(schema: &Schema, name: &str) -> Option<ListStyle> {
    schema.parent_spec(name).and_then(|spec| spec.list)
}

pub(crate) fn is_code_like(schema: &Schema, block: &Block) -> bool {
    spec(schema, block).is_some_and(|spec| spec.code_like)
}

pub(crate) fn takes_block_rules(schema: &Schema, block: &Block) -> bool {
    spec(schema, block).is_some_and(|spec| spec.block_rules)
        && block.parents.iter().all(|name| {
            is_list_item_name(schema, name)
                || schema
                    .parent_spec(name)
                    .is_some_and(|spec| spec.rules_inside)
        })
}

pub(crate) fn enter(schema: &Schema, block: &Block) -> Enter {
    spec(schema, block).map_or(Enter::Continue, |spec| spec.enter.clone())
}

pub(crate) fn enter_on_empty(schema: &Schema, block: &Block) -> EnterOnEmpty {
    spec(schema, block).map_or(EnterOnEmpty::Split, |spec| spec.enter_on_empty)
}

pub(crate) fn backspace_at_start(schema: &Schema, block: &Block) -> BackspaceAtStart {
    spec(schema, block).map_or(BackspaceAtStart::Join, |spec| spec.backspace_at_start)
}

pub(crate) fn not_cell_start(mut block: Block) -> Block {
    if block.is_cell() {
        for key in [
            crate::model::ROWSPAN_ATTR,
            crate::model::COLSPAN_ATTR,
            crate::model::HEADER_ATTR,
            crate::model::tables::WIDTH_ATTR,
        ] {
            block.attrs.remove(key);
        }
    }
    block
}
