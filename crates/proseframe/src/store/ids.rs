use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

const ROOT: &str = "_root";

macro_rules! opaque_id {
    ($(#[$doc:meta])* $name:ident, $check:expr) => {
        $(#[$doc])*
        #[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(Arc<str>);

        impl $name {
            /// The id as the store wrote it.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), self.0)
            }
        }

        impl FromStr for $name {
            type Err = IdParseError;

            fn from_str(s: &str) -> Result<Self, IdParseError> {
                if s.is_empty() {
                    return Err(IdParseError::Empty);
                }
                let check: fn(&str) -> Result<(), IdParseError> = $check;
                check(s)?;
                Ok($name(Arc::from(s)))
            }
        }

        impl From<String> for $name {
            fn from(s: String) -> Self {
                $name(Arc::from(s))
            }
        }

        impl From<&str> for $name {
            fn from(s: &str) -> Self {
                $name(Arc::from(s))
            }
        }
    };
}

opaque_id! {
    /// One element of the sequence: a character or a block marker, or one
    /// element of a list. Issued once, never reused, and it keeps naming
    /// the same element after that element is deleted (a cursor on it
    /// still resolves).
    ElementId,
    |s| match s {
        "s" | "e" => Err(IdParseError::Reserved),
        _ if s.starts_with('-') => Err(IdParseError::Reserved),
        _ => Ok(()),
    }
}

opaque_id! {
    /// A map, a list or the text sequence. [`ObjectId::root`] is the
    /// document's root map, under which the named roots (`content`,
    /// `meta`, ...) sit.
    ObjectId,
    |_| Ok(())
}

impl ObjectId {
    /// The root map every document has. Its string form is `_root` in
    /// every store.
    pub fn root() -> ObjectId {
        ObjectId(Arc::from(ROOT))
    }

    /// True for the root map.
    pub fn is_root(&self) -> bool {
        &*self.0 == ROOT
    }

    /// The same identity as an element of the sequence (a block marker
    /// is both).
    pub fn as_element(&self) -> ElementId {
        ElementId(Arc::clone(&self.0))
    }
}

impl ElementId {
    /// The same identity as an object (a block marker is both).
    pub fn as_object(&self) -> ObjectId {
        ObjectId(Arc::clone(&self.0))
    }
}

/// Something [`Store::abandon`](crate::store::Store::abandon) put back
/// under a new id: an element or object the abandoned transaction
/// deleted (`old`), and the copy that stands for it now (`new`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Replaced {
    /// A character or block marker of the sequence, or an element of a
    /// list.
    Element {
        /// The id the transaction deleted.
        old: ElementId,
        /// The id of what stands for it now.
        new: ElementId,
    },
    /// A map or a list, or a block marker.
    Object {
        /// The id the transaction deleted.
        old: ObjectId,
        /// The id of what stands for it now.
        new: ObjectId,
    },
}

impl Replaced {
    /// The old and the new id in their string forms, which elements and
    /// objects share.
    pub fn as_strs(&self) -> (&str, &str) {
        match self {
            Replaced::Element { old, new } => (old.as_str(), new.as_str()),
            Replaced::Object { old, new } => (old.as_str(), new.as_str()),
        }
    }
}

/// Why an id or a cursor did not parse.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum IdParseError {
    /// The string was empty.
    Empty,
    /// An element id in a form a cursor's string reads otherwise: `s`,
    /// `e`, or starting with `-` (see [`ElementId`]).
    Reserved,
}

impl fmt::Display for IdParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IdParseError::Empty => f.write_str("an id cannot be empty"),
            IdParseError::Reserved => {
                f.write_str("an element id cannot be `s`, `e` or start with `-`")
            }
        }
    }
}

impl std::error::Error for IdParseError {}

/// Which way a cursor moves when the element it names is deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    /// Falls back towards the front; where exactly, once the element is
    /// deleted, is the store's to define (see [`Cursor`]).
    Before,
    /// Resolves to the next surviving element, or the end.
    After,
}

/// A stable place in the sequence: the start, the end, or an element
/// with the side to fall to when that element is gone.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Cursor {
    /// Position 0, whatever happens.
    Start,
    /// The end of the sequence, whatever its length.
    End,
    /// An element, with the side to fall to.
    At(ElementId, Side),
}

impl Cursor {
    /// An `After` cursor on `id`: the one whose string is the id's.
    pub fn after(id: &ElementId) -> Cursor {
        Cursor::At(id.clone(), Side::After)
    }
}

impl fmt::Display for Cursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Cursor::Start => f.write_str("s"),
            Cursor::End => f.write_str("e"),
            Cursor::At(id, Side::After) => f.write_str(id.as_str()),
            Cursor::At(id, Side::Before) => write!(f, "-{}", id.as_str()),
        }
    }
}

impl fmt::Debug for Cursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Cursor({self})")
    }
}

impl FromStr for Cursor {
    type Err = IdParseError;

    fn from_str(s: &str) -> Result<Self, IdParseError> {
        match s {
            "" => Err(IdParseError::Empty),
            "s" => Ok(Cursor::Start),
            "e" => Ok(Cursor::End),
            _ => match s.strip_prefix('-') {
                Some(rest) => Ok(Cursor::At(rest.parse()?, Side::Before)),
                None => Ok(Cursor::At(s.parse()?, Side::After)),
            },
        }
    }
}

/// A point in a store's history, compared only for equality: "has
/// anything been committed since". Automerge's are its heads; the
/// in-memory store's and the Yrs store's a nonce and a counter. Opaque bytes, shown as hex.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Version(Arc<[u8]>);

impl Version {
    /// Wrap a store's own bytes.
    pub fn from_bytes(bytes: impl Into<Arc<[u8]>>) -> Version {
        Version(bytes.into())
    }

    /// The bytes the store gave.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Version(")?;
        for byte in self.0.iter() {
            write!(f, "{byte:02x}")?;
        }
        f.write_str(")")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_through_their_string_form() {
        let id: ElementId = "7@memory-abc".parse().unwrap();
        assert_eq!(id.to_string(), "7@memory-abc");
        assert_eq!(id.as_object().to_string(), id.to_string());
        assert_eq!(id.as_object().as_element(), id);
        assert_eq!("".parse::<ElementId>(), Err(IdParseError::Empty));
        assert!(ObjectId::root().is_root());
        assert_eq!(ObjectId::root().to_string(), "_root");
    }

    #[test]
    fn an_after_cursor_and_its_element_share_one_string() {
        let id: ElementId = "3@x".parse().unwrap();
        assert_eq!(Cursor::after(&id).to_string(), "3@x");
        assert_eq!(Cursor::At(id.clone(), Side::Before).to_string(), "-3@x");
        assert_eq!("3@x".parse::<Cursor>().unwrap(), Cursor::after(&id));
        assert_eq!(
            "-3@x".parse::<Cursor>().unwrap(),
            Cursor::At(id, Side::Before)
        );
        assert_eq!("s".parse::<Cursor>().unwrap(), Cursor::Start);
        assert_eq!("e".parse::<Cursor>().unwrap(), Cursor::End);
        assert_eq!("".parse::<Cursor>(), Err(IdParseError::Empty));
    }

    #[test]
    fn an_element_id_in_a_reserved_form_does_not_parse() {
        for reserved in ["s", "e", "-", "-3@x", "--"] {
            assert_eq!(
                reserved.parse::<ElementId>(),
                Err(IdParseError::Reserved),
                "{reserved}"
            );
        }
        assert_eq!("--3@x".parse::<Cursor>(), Err(IdParseError::Reserved));
        assert_eq!("-s".parse::<Cursor>(), Err(IdParseError::Reserved));
        for id in ["3@x", "x-", "e@1", "s1"] {
            let id: ElementId = id.parse().unwrap();
            for c in [Cursor::after(&id), Cursor::At(id.clone(), Side::Before)] {
                assert_eq!(c.to_string().parse::<Cursor>(), Ok(c));
            }
        }
        assert_eq!(
            "s".parse::<ObjectId>().map(|o| o.to_string()),
            Ok("s".into())
        );
    }

    #[test]
    fn versions_compare_by_bytes_and_show_as_hex() {
        let a = Version::from_bytes(vec![0, 255]);
        let b = Version::from_bytes(vec![0, 255]);
        assert_eq!(a, b);
        assert_ne!(a, Version::from_bytes(vec![1]));
        assert_eq!(format!("{a:?}"), "Version(00ff)");
    }
}
