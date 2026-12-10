#[cfg(doctest)]
#[allow(non_camel_case_types)]
mod pages {
    include!(concat!(env!("OUT_DIR"), "/pages.rs"));
}
