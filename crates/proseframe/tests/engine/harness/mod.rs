#![allow(unreachable_pub)]
#![allow(dead_code, unused_imports, unused_macros)]

pub mod apply;
pub mod builder;
pub mod cases;
pub mod notation;

pub use apply::{
    Act, Effect, Failure, Ran, Remote, Verdict, apply, apply_changes, apply_refused,
    apply_selecting, check, clock, editor_for, key, perform, run, run_on, run_with, same_document,
    seq, unrepresentable,
};
pub use builder::{
    Built, Node, Place, StartSelection, Store, Tag, c, c_anchor, c_cursor, c_cursor_before,
    c_empty, c_head, c_text, c11, h, h_cursor, h_empty, h11,
};
pub use cases::{
    Case, act_of, copied, document_under, each_ends_as, each_ends_as_on, editor_at, named, press,
};
pub use notation::{render, shown};

macro_rules! node_macros {
    ($d:tt $($name:ident => $kind:expr;)*) => {$(
        macro_rules! $name {
            ($d($d c:expr),* $d(,)?) => {
                crate::harness::builder::node(
                    $kind,
                    vec![$d(crate::harness::builder::Child::from($d c)),*],
                )
            };
        }
    )*};
}

node_macros! { $
    p => crate::harness::builder::Kind::P;
    h1 => crate::harness::builder::Kind::H(1);
    h2 => crate::harness::builder::Kind::H(2);
    h3 => crate::harness::builder::Kind::H(3);
    h4 => crate::harness::builder::Kind::H(4);
    h5 => crate::harness::builder::Kind::H(5);
    h6 => crate::harness::builder::Kind::H(6);
    pre => crate::harness::builder::Kind::Pre;
    code_block => crate::harness::builder::Kind::Pre;
    blockquote => crate::harness::builder::Kind::Blockquote;
    ul => crate::harness::builder::Kind::Ul;
    ol => crate::harness::builder::Kind::Ol;
    li => crate::harness::builder::Kind::Li;
    hr => crate::harness::builder::Kind::Hr;
    table => crate::harness::builder::Kind::Table;
    tr => crate::harness::builder::Kind::Tr;
    aside => crate::harness::builder::Kind::Container("aside");
    section => crate::harness::builder::Kind::Container("section");
    callout => crate::harness::builder::Kind::Container("callout");
}

macro_rules! cell_macros {
    ($d:tt $($name:ident => $header:expr;)*) => {$(
        macro_rules! $name {
            ({ $d($d key:ident : $d val:expr),* $d(,)? } $d(, $d c:expr)* $d(,)?) => {
                crate::harness::builder::cell(
                    crate::harness::builder::CellAttrs::new($header)$d(.$d key($d val))*,
                    vec![$d(crate::harness::builder::Child::from($d c)),*],
                )
            };
            ($d($d c:expr),* $d(,)?) => {
                $name!({} $d(, $d c)*)
            };
        }
    )*};
}

cell_macros! { $
    td => false;
    th => true;
}

macro_rules! doc {
    ($($c:expr),* $(,)?) => {
        crate::harness::builder::Built::from_tree(crate::harness::builder::node(
            crate::harness::builder::Kind::Doc,
            vec![$(crate::harness::builder::Child::from($c)),*],
        ))
    };
}

macro_rules! br {
    () => {
        crate::harness::builder::hard_break()
    };
}

macro_rules! img {
    () => {
        crate::harness::builder::image()
    };
}

macro_rules! mark_macros {
    ($d:tt $($name:ident => $mark:expr;)*) => {$(
        macro_rules! $name {
            ($d($d c:expr),* $d(,)?) => {
                crate::harness::builder::marked(
                    proseframe::model::Mark::flag($mark),
                    vec![$d(crate::harness::builder::Child::from($d c)),*],
                )
            };
        }
    )*};
}

mark_macros! { $
    em => proseframe::model::builtin::ITALIC;
    strong => proseframe::model::builtin::BOLD;
    code => proseframe::model::builtin::CODE;
    s => proseframe::model::builtin::STRIKETHROUGH;
    u => proseframe::model::builtin::UNDERLINE;
}

macro_rules! a {
    ({ href: $href:expr } $(, $c:expr)* $(,)?) => {
        crate::harness::builder::marked(
            proseframe::model::Mark::with_attr(proseframe::model::builtin::LINK, "href", $href),
            vec![$(crate::harness::builder::Child::from($c)),*],
        )
    };
    ($($c:expr),* $(,)?) => {
        a!({ href: "foo" } $(, $c)*)
    };
}
