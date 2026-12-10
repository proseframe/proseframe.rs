//! Keystrokes, platforms and the data-driven keymap.
//!
//! A [`Keystroke`] is parsed from strings like `"cmd-b"`, `"shift-enter"`,
//! `"alt-backspace"`. The pseudo-modifier `mod` stands for `cmd` on Mac and
//! `ctrl` elsewhere and is resolved by the [`Platform`] when a binding is
//! added to a [`Keymap`]. [`Keymap::defaults`] holds the standard bindings;
//! the app can start from it or from [`Keymap::empty`].
//!
//! A [`Keymap`] is a **stack of layers**. Every keymap has at least one,
//! and [`Keymap::bind`] and friends always write to the top of it, so a
//! caller that never pushes a layer sees exactly the flat table this used
//! to be. [`Keymap::push_layer`] starts a new one: a lookup runs from the
//! top down, so a later layer overrides an earlier one for the same
//! keystroke, and [`Keymap::unbind`] leaves an explicit *shadow* that
//! hides the layers beneath without disturbing them. Popping the layer
//! puts everything underneath back exactly as it was, which is what a
//! plugin, a mode or a modal dialog wants.

use std::collections::HashMap;
use std::fmt;

use crate::model::{Block, Mark, builtin};

use crate::engine::command::{Command, Direction, Granularity, MoveUnit};

/// The environment variable that names the platform [`Platform::current`]
/// answers in a build with the `internals` feature.
#[cfg(feature = "internals")]
pub const PLATFORM_VAR: &str = "PROSEFRAME_PLATFORM";

/// The operating system, for the `mod` modifier and platform conventions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Platform {
    /// macOS: `mod` is `cmd`, word movement is `alt`.
    Mac,
    /// Windows: `mod` is `ctrl`, word movement is `ctrl`.
    Windows,
    /// Linux: like Windows.
    Linux,
}

impl Platform {
    /// The platform this binary was compiled for (Linux for anything that is
    /// neither macOS nor Windows).
    ///
    /// With the `internals` feature, the environment variable
    /// `PROSEFRAME_PLATFORM` (`PLATFORM_VAR`) names another one instead:
    /// `mac`, `windows` or `linux`. A suite run with it presses its keys
    /// against that platform's keymap, which is how the keymap of a
    /// platform the machine is not is tried. Only the keymap and the
    /// conventions read from this answer change: code compiled for one
    /// operating system alone stays as it was.
    pub fn current() -> Platform {
        #[cfg(feature = "internals")]
        if let Some(platform) = Platform::asked() {
            return platform;
        }
        Platform::compiled()
    }

    #[cfg(feature = "internals")]
    fn asked() -> Option<Platform> {
        static ASKED: std::sync::OnceLock<Option<Platform>> = std::sync::OnceLock::new();
        *ASKED.get_or_init(|| {
            let asked = std::env::var(PLATFORM_VAR).unwrap_or_default();
            match asked.as_str() {
                "" => None,
                "mac" => Some(Platform::Mac),
                "windows" => Some(Platform::Windows),
                "linux" => Some(Platform::Linux),
                _ => panic!("{PLATFORM_VAR}={asked}: not a platform (mac, windows or linux)"),
            }
        })
    }

    fn compiled() -> Platform {
        if cfg!(target_os = "macos") {
            Platform::Mac
        } else if cfg!(target_os = "windows") {
            Platform::Windows
        } else {
            Platform::Linux
        }
    }

    /// True on macOS.
    pub fn is_mac(self) -> bool {
        self == Platform::Mac
    }
}

/// A key with modifiers.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Keystroke {
    /// The key: a single character such as `"a"` or `"*"` (parsing reads
    /// an upper-case letter as its lower case with `shift`, the spelling
    /// the front ends deliver), or a named key: `enter`, `backspace`,
    /// `delete`, `tab`, `space`, `escape`, `left`, `right`, `up`, `down`,
    /// `home`, `end`, `pageup`, `pagedown`.
    pub key: String,
    /// Command (Mac) / Windows key.
    pub cmd: bool,
    /// Control.
    pub ctrl: bool,
    /// Option / Alt.
    pub alt: bool,
    /// Shift.
    pub shift: bool,
}

/// A keystroke string that could not be parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyParseError(pub String);

impl fmt::Display for KeyParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid keystroke: {}", self.0)
    }
}

impl std::error::Error for KeyParseError {}

impl Keystroke {
    /// A plain key with no modifiers.
    pub fn key(key: &str) -> Keystroke {
        Keystroke {
            key: key.to_owned(),
            cmd: false,
            ctrl: false,
            alt: false,
            shift: false,
        }
    }

    /// This keystroke with Command (Mac) / the Windows key held or not.
    #[must_use]
    pub fn with_cmd(mut self, held: bool) -> Keystroke {
        self.cmd = held;
        self
    }

    /// This keystroke with Control held or not.
    #[must_use]
    pub fn with_ctrl(mut self, held: bool) -> Keystroke {
        self.ctrl = held;
        self
    }

    /// This keystroke with Option / Alt held or not.
    #[must_use]
    pub fn with_alt(mut self, held: bool) -> Keystroke {
        self.alt = held;
        self
    }

    /// This keystroke with Shift held or not.
    #[must_use]
    pub fn with_shift(mut self, held: bool) -> Keystroke {
        self.shift = held;
        self
    }

    /// Parse `"cmd-shift-z"`, `"alt-backspace"`, `"enter"`, ... Modifier
    /// names: `cmd` (`command`, `super`, `win`), `ctrl` (`control`), `alt`
    /// (`opt`, `option`), `shift`. `mod` needs a platform: use
    /// [`Self::parse_for`]. A `-` key is written `"-"` or `"cmd--"`.
    ///
    /// # Errors
    ///
    /// [`KeyParseError`] for an empty string, an unknown modifier or key, a separator with no
    /// modifier before it, and `mod`, which needs a platform.
    pub fn parse(s: &str) -> Result<Keystroke, KeyParseError> {
        Self::parse_with(s, None)
    }

    /// Like [`Self::parse`], resolving `mod` for `platform`.
    ///
    /// # Errors
    ///
    /// [`KeyParseError`] for an empty string, an unknown modifier or key, or a separator with no
    /// modifier before it.
    pub fn parse_for(s: &str, platform: Platform) -> Result<Keystroke, KeyParseError> {
        Self::parse_with(s, Some(platform))
    }

    fn parse_with(s: &str, platform: Option<Platform>) -> Result<Keystroke, KeyParseError> {
        let s = s.trim();
        if s.is_empty() {
            return Err(KeyParseError(s.to_owned()));
        }
        let last_char = s.char_indices().last().map(|(i, _)| i).unwrap_or(0);
        let (mods, key) = match s[..last_char].rfind('-') {
            Some(0) => return Err(KeyParseError(s.to_owned())),
            Some(i) => (&s[..i], &s[i + 1..]),
            None => ("", s),
        };
        let (key, shift) = Self::normalize_key(key)?;
        let mut ks = Keystroke::key(&key);
        ks.shift = shift;
        if !mods.is_empty() {
            for m in mods.split('-') {
                match m.to_ascii_lowercase().as_str() {
                    "cmd" | "command" | "super" | "win" | "meta" => ks.cmd = true,
                    "ctrl" | "control" => ks.ctrl = true,
                    "alt" | "opt" | "option" => ks.alt = true,
                    "shift" => ks.shift = true,
                    "mod" => match platform {
                        Some(p) if p.is_mac() => ks.cmd = true,
                        Some(_) => ks.ctrl = true,
                        None => return Err(KeyParseError(format!("{s}: `mod` needs a platform"))),
                    },
                    _ => return Err(KeyParseError(s.to_owned())),
                }
            }
        }
        Ok(ks)
    }

    fn normalize_key(key: &str) -> Result<(String, bool), KeyParseError> {
        let mut chars = key.chars();
        let (Some(c), rest) = (chars.next(), chars.next()) else {
            return Err(KeyParseError(key.to_owned()));
        };
        if rest.is_none() {
            if c.is_control() {
                return Err(KeyParseError(key.escape_default().to_string()));
            }
            let mut lower = c.to_lowercase();
            if let (Some(l), None) = (lower.next(), lower.next())
                && l != c
            {
                return Ok((l.to_string(), true));
            }
            return Ok((key.to_owned(), false));
        }
        let lower = key.to_ascii_lowercase();
        Ok((
            match lower.as_str() {
                "return" => "enter".into(),
                "esc" => "escape".into(),
                "del" => "delete".into(),
                "enter" | "backspace" | "delete" | "tab" | "space" | "escape" | "left"
                | "right" | "up" | "down" | "home" | "end" | "pageup" | "pagedown" => lower,
                _ => return Err(KeyParseError(key.to_owned())),
            },
            false,
        ))
    }

    /// The text this keystroke types when it is not bound: a single
    /// character (or a space) without `cmd`, `ctrl` or `alt`; a letter
    /// with shift held is its upper case.
    pub fn printable(&self) -> Option<String> {
        if self.cmd || self.ctrl || self.alt {
            return None;
        }
        if self.key == "space" {
            return Some(" ".into());
        }
        let mut chars = self.key.chars();
        let c = chars.next()?;
        if chars.next().is_some() || c.is_control() {
            return None;
        }
        if self.shift {
            let mut upper = c.to_uppercase();
            if let (Some(u), None) = (upper.next(), upper.next()) {
                return Some(u.to_string());
            }
        }
        Some(self.key.clone())
    }
}

impl fmt::Display for Keystroke {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ctrl {
            f.write_str("ctrl-")?;
        }
        if self.alt {
            f.write_str("alt-")?;
        }
        if self.shift {
            f.write_str("shift-")?;
        }
        if self.cmd {
            f.write_str("cmd-")?;
        }
        if self.key == " " {
            return f.write_str("space");
        }
        f.write_str(&self.key)
    }
}

impl std::str::FromStr for Keystroke {
    type Err = KeyParseError;

    fn from_str(s: &str) -> Result<Keystroke, KeyParseError> {
        Keystroke::parse(s)
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Binding {
    To(Command),
    Shadowed,
}

#[derive(Clone, Debug)]
struct Layer {
    name: String,
    bindings: HashMap<Keystroke, Binding>,
}

/// A stack of keystroke-to-command layers, later layers overriding
/// earlier ones. See the module docs.
#[derive(Clone, Debug)]
pub struct Keymap {
    platform: Platform,
    layers: Vec<Layer>,
}

impl Keymap {
    /// No bindings; `mod` resolves for `platform`. One layer, named
    /// `base`.
    pub fn empty(platform: Platform) -> Keymap {
        Keymap {
            platform,
            layers: vec![Layer {
                name: "base".into(),
                bindings: HashMap::new(),
            }],
        }
    }

    /// The platform `mod` resolves for.
    pub fn platform(&self) -> Platform {
        self.platform
    }

    /// Start a new, empty layer on top. Everything bound from now on goes
    /// into it and overrides the layers beneath for the same keystroke.
    pub fn push_layer(&mut self, name: impl Into<String>) -> &mut Keymap {
        self.layers.push(Layer {
            name: name.into(),
            bindings: HashMap::new(),
        });
        self
    }

    /// Drop the top layer and return its name, uncovering everything it
    /// overrode or shadowed. `None` for the bottom layer, which stays.
    pub fn pop_layer(&mut self) -> Option<String> {
        if self.layers.len() > 1 {
            self.layers.pop().map(|layer| layer.name)
        } else {
            None
        }
    }

    /// Drop the topmost layer with this name (and only that one),
    /// wherever it is in the stack. `false` when there is none, or when
    /// it is the bottom layer.
    pub fn remove_layer(&mut self, name: &str) -> bool {
        let Some(i) = self.layers.iter().rposition(|l| l.name == name) else {
            return false;
        };
        if i == 0 {
            return false;
        }
        self.layers.remove(i);
        true
    }

    /// The layer names, bottom first.
    pub fn layer_names(&self) -> Vec<&str> {
        self.layers.iter().map(|l| l.name.as_str()).collect()
    }

    /// How many layers there are (at least one).
    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }

    fn top(&mut self) -> &mut Layer {
        self.layers.last_mut().expect("never empty")
    }

    /// Bind a keystroke in the top layer (replacing whatever that layer
    /// said about it).
    pub fn bind(&mut self, keystroke: Keystroke, command: Command) -> &mut Keymap {
        self.top().bindings.insert(keystroke, Binding::To(command));
        self
    }

    /// Bind by string; `mod` resolves for the keymap's platform.
    ///
    /// # Panics
    /// On an unparsable keystroke: bindings are written by the app, so a
    /// bad one is a programming error.
    pub fn bind_str(&mut self, keystroke: &str, command: Command) -> &mut Keymap {
        let ks = Keystroke::parse_for(keystroke, self.platform)
            .unwrap_or_else(|e| panic!("keymap binding: {e}"));
        self.bind(ks, command)
    }

    /// Unbind a keystroke: the top layer shadows it, so nothing lower in
    /// the stack answers for it either. Returns whatever was visible
    /// before. Popping the layer brings the lower binding back.
    ///
    /// With one layer this is exactly the old "remove the binding".
    pub fn unbind(&mut self, keystroke: &Keystroke) -> Option<Command> {
        let previous = self.lookup(keystroke).cloned();
        self.top()
            .bindings
            .insert(keystroke.clone(), Binding::Shadowed);
        previous
    }

    /// Unbind by string; `mod` resolves for the keymap's platform.
    ///
    /// # Panics
    /// On an unparsable keystroke.
    pub fn unbind_str(&mut self, keystroke: &str) -> Option<Command> {
        let ks = Keystroke::parse_for(keystroke, self.platform)
            .unwrap_or_else(|e| panic!("keymap binding: {e}"));
        self.unbind(&ks)
    }

    /// The command bound to a keystroke: the topmost layer that mentions
    /// it decides, and a layer that shadows it answers nothing.
    ///
    /// A chord on a character key is looked up the way prosemirror-keymap's
    /// `keydownHandler` looks it up, because the front ends do not agree
    /// on how to spell one. macOS (through GPUI) reports `cmd-shift-8` as
    /// `cmd-*` with the shift dropped, since that is the character the
    /// chord produces; egui reports the key, `cmd-shift-8`; and a binding
    /// may be written either way (`mod-shift-8`, `mod->`). So after the
    /// exact spelling, a shifted symbol is tried as its unshifted key with
    /// shift, and an unshifted key held with shift as its symbol without —
    /// the two directions of w3c-keyname's `shift` table, read by character
    /// because the engine is never given a key code.
    pub fn lookup(&self, keystroke: &Keystroke) -> Option<&Command> {
        if let Some(command) = self.lookup_exact(keystroke) {
            return Some(command);
        }
        let mut chars = keystroke.key.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
            return None;
        };
        if c == ' ' {
            return None;
        }
        if keystroke.shift {
            if unshifted_key(c).is_some() {
                let without = Keystroke {
                    shift: false,
                    ..keystroke.clone()
                };
                if let Some(command) = self.lookup_exact(&without) {
                    return Some(command);
                }
            }
            if let Some(symbol) = shifted_symbol(c) {
                let as_symbol = Keystroke {
                    key: symbol.to_string(),
                    shift: false,
                    ..keystroke.clone()
                };
                if let Some(command) = self.lookup_exact(&as_symbol) {
                    return Some(command);
                }
            }
        }
        if (keystroke.cmd || keystroke.ctrl || keystroke.alt)
            && let Some(base) = unshifted_key(c)
        {
            let from_base = Keystroke {
                key: base.to_string(),
                shift: true,
                ..keystroke.clone()
            };
            if let Some(command) = self.lookup_exact(&from_base) {
                return Some(command);
            }
        }
        None
    }

    fn lookup_exact(&self, keystroke: &Keystroke) -> Option<&Command> {
        for layer in self.layers.iter().rev() {
            match layer.bindings.get(keystroke) {
                Some(Binding::To(command)) => return Some(command),
                Some(Binding::Shadowed) => return None,
                None => {}
            }
        }
        None
    }

    /// Every visible binding, sorted by keystroke text (for docs and
    /// tests): what the whole stack answers, shadows left out.
    pub fn bindings(&self) -> Vec<(Keystroke, Command)> {
        let mut seen: HashMap<&Keystroke, &Binding> = HashMap::new();
        for layer in self.layers.iter().rev() {
            for (keystroke, binding) in &layer.bindings {
                seen.entry(keystroke).or_insert(binding);
            }
        }
        let mut out: Vec<(Keystroke, Command)> = seen
            .into_iter()
            .filter_map(|(k, b)| match b {
                Binding::To(c) => Some((k.clone(), c.clone())),
                Binding::Shadowed => None,
            })
            .collect();
        out.sort_by_key(|(k, _)| k.to_string());
        out
    }

    /// The default bindings for a platform. See the crate README for the
    /// full table.
    pub fn defaults(platform: Platform) -> Keymap {
        use Command::*;
        let mut k = Keymap::empty(platform);
        k.layers[0].name = "defaults".into();
        let word = if platform.is_mac() { "alt" } else { "ctrl" };

        k.bind_str("backspace", DeleteBackward(Granularity::Grapheme));
        k.bind_str("shift-backspace", DeleteBackward(Granularity::Grapheme));
        k.bind_str("delete", DeleteForward(Granularity::Grapheme));
        k.bind_str(
            &format!("{word}-backspace"),
            DeleteBackward(Granularity::Word),
        );
        k.bind_str(&format!("{word}-delete"), DeleteForward(Granularity::Word));
        k.bind_str("enter", SplitBlock);
        k.bind_str("shift-enter", InsertLineBreak);
        k.bind_str("mod-enter", InsertLineBreak);
        k.bind_str(
            "up",
            CodeBlockArrow {
                direction: Direction::Backward,
            },
        );
        k.bind_str(
            "down",
            CodeBlockArrow {
                direction: Direction::Forward,
            },
        );
        k.bind_str("tab", IndentListItem);
        k.bind_str("shift-tab", Lift);

        k.bind_str("mod-b", ToggleFormat(Mark::flag(builtin::BOLD)));
        k.bind_str("mod-i", ToggleFormat(Mark::flag(builtin::ITALIC)));
        k.bind_str("mod-u", ToggleFormat(Mark::flag(builtin::UNDERLINE)));
        k.bind_str(
            "mod-shift-x",
            ToggleFormat(Mark::flag(builtin::STRIKETHROUGH)),
        );
        k.bind_str("mod-e", ToggleFormat(Mark::flag(builtin::CODE)));
        k.bind_str(
            "mod-shift-=",
            ToggleFormat(Mark::flag(builtin::SUPERSCRIPT)),
        );
        k.bind_str("mod-=", ToggleFormat(Mark::flag(builtin::SUBSCRIPT)));
        k.bind_str("mod-shift-k", ToggleFormat(Mark::flag(builtin::SMALL_CAPS)));
        k.bind_str("mod-\\", ClearFormatting);
        k.bind_str(
            "mod-k",
            ToggleLink {
                href: String::new(),
            },
        );

        k.bind_str("mod-alt-0", SetBlockType(Block::new(builtin::PARAGRAPH)));
        for level in 1..=6u8 {
            k.bind_str(
                &format!("mod-alt-{level}"),
                ToggleBlockType(Block::new(builtin::HEADING).with_attr("level", level)),
            );
        }
        k.bind_str("mod-shift-8", ToggleList(builtin::BULLET_ITEM.to_owned()));
        k.bind_str("mod-shift-7", ToggleList(builtin::ORDERED_ITEM.to_owned()));
        k.bind_str(
            "mod-shift-9",
            ToggleBlockType(Block::new(builtin::PARAGRAPH).within(builtin::BLOCKQUOTE)),
        );
        k.bind_str(
            "mod->",
            ToggleBlockType(Block::new(builtin::PARAGRAPH).within(builtin::BLOCKQUOTE)),
        );
        k.bind_str(
            "mod-shift-b",
            ToggleBlockType(Block::new(builtin::PARAGRAPH).within(builtin::BLOCKQUOTE)),
        );
        k.bind_str(
            "mod-alt-c",
            ToggleBlockType(Block::new(builtin::CODE_BLOCK)),
        );
        k.bind_str("mod-`", ToggleBlockType(Block::new(builtin::CODE_BLOCK)));

        k.bind_str("mod-z", Undo);
        k.bind_str("mod-shift-z", Redo);
        if !platform.is_mac() {
            k.bind_str("ctrl-y", Redo);
        }
        k.bind_str("mod-a", SelectAll);
        k.bind_str("mod-c", Copy);
        k.bind_str("mod-x", Cut);

        for (dir, key) in [(Direction::Backward, "left"), (Direction::Forward, "right")] {
            for extend in [false, true] {
                let shift = if extend { "shift-" } else { "" };
                k.bind_str(
                    &format!("{shift}{key}"),
                    MoveBy {
                        unit: MoveUnit::Grapheme,
                        direction: dir,
                        extend,
                    },
                );
                k.bind_str(
                    &format!("{word}-{shift}{key}"),
                    MoveBy {
                        unit: MoveUnit::Word,
                        direction: dir,
                        extend,
                    },
                );
            }
        }
        for (dir, key, edge) in [
            (Direction::Backward, "up", "home"),
            (Direction::Forward, "down", "end"),
        ] {
            for extend in [false, true] {
                let shift = if extend { "shift-" } else { "" };
                let by_block = MoveBy {
                    unit: MoveUnit::BlockBoundary,
                    direction: dir,
                    extend,
                };
                let to_edge = MoveBy {
                    unit: MoveUnit::DocumentBoundary,
                    direction: dir,
                    extend,
                };
                if platform.is_mac() {
                    k.bind_str(&format!("alt-{shift}{key}"), by_block);
                    k.bind_str(&format!("cmd-{shift}{key}"), to_edge);
                } else {
                    k.bind_str(&format!("ctrl-{shift}{key}"), by_block);
                    k.bind_str(&format!("ctrl-{shift}{edge}"), to_edge);
                }
            }
        }

        if platform.is_mac() {
            k.bind_str("ctrl-a", SelectTextblockStart);
            k.bind_str("ctrl-e", SelectTextblockEnd);
        }
        k
    }
}

const SHIFT_PAIRS: &[(char, char)] = &[
    ('0', ')'),
    ('1', '!'),
    ('2', '@'),
    ('3', '#'),
    ('4', '$'),
    ('5', '%'),
    ('6', '^'),
    ('7', '&'),
    ('8', '*'),
    ('9', '('),
    (';', ':'),
    ('=', '+'),
    ('-', '_'),
    (',', '<'),
    ('.', '>'),
    ('/', '?'),
    ('`', '~'),
    ('[', '{'),
    ('\\', '|'),
    (']', '}'),
    ('\'', '"'),
];

fn shifted_symbol(key: char) -> Option<char> {
    SHIFT_PAIRS
        .iter()
        .find(|(base, _)| *base == key)
        .map(|(_, symbol)| *symbol)
}

fn unshifted_key(symbol: char) -> Option<char> {
    SHIFT_PAIRS
        .iter()
        .find(|(_, s)| *s == symbol)
        .map(|(base, _)| *base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chord_on_a_character_key_is_found_however_it_is_spelled() {
        let mut k = Keymap::empty(Platform::Mac);
        k.bind_str("mod-shift-8", Command::SelectAll);
        k.bind_str("mod->", Command::Undo);
        let ks = |key: &str, shift: bool| Keystroke {
            key: key.to_owned(),
            cmd: true,
            ctrl: false,
            alt: false,
            shift,
        };
        assert_eq!(
            k.lookup(&ks("8", true)),
            Some(&Command::SelectAll),
            "as bound"
        );
        assert_eq!(
            k.lookup(&ks("*", false)),
            Some(&Command::SelectAll),
            "GPUI's spelling"
        );
        assert_eq!(
            k.lookup(&ks("*", true)),
            Some(&Command::SelectAll),
            "symbol with shift"
        );
        assert_eq!(k.lookup(&ks(">", false)), Some(&Command::Undo), "as bound");
        assert_eq!(
            k.lookup(&ks(".", true)),
            Some(&Command::Undo),
            "egui's spelling"
        );
        assert_eq!(k.lookup(&ks("8", false)), None, "cmd-8 is not cmd-shift-8");
        assert_eq!(k.lookup(&ks(".", false)), None, "cmd-. is not cmd->");
        k.bind_str("mod-c", Command::Redo);
        assert_eq!(k.lookup(&ks("c", true)), None, "cmd-shift-c is not cmd-c");
        let plain = Keystroke {
            cmd: false,
            ..ks("*", false)
        };
        assert_eq!(k.lookup(&plain), None, "a typed * is not a chord");
    }

    #[test]
    fn parses_keystrokes() {
        let k = Keystroke::parse("cmd-shift-z").unwrap();
        assert!(k.cmd && k.shift && !k.ctrl && !k.alt);
        assert_eq!(k.key, "z");
        assert_eq!(k.to_string(), "shift-cmd-z");
        assert_eq!(Keystroke::parse("Return").unwrap().key, "enter");
        assert_eq!(Keystroke::parse("cmd--").unwrap().key, "-");
        assert_eq!(Keystroke::parse("-").unwrap().key, "-");
        assert!(Keystroke::parse("mod-b").is_err());
        assert!(Keystroke::parse_for("mod-b", Platform::Mac).unwrap().cmd);
        assert!(Keystroke::parse_for("mod-b", Platform::Linux).unwrap().ctrl);
        assert!(Keystroke::parse("hyper-b").is_err());
        assert!(Keystroke::parse("bogus").is_err());
    }

    #[test]
    fn keystroke_strings_are_strict() {
        for bad in ["--", "-x", "\0", "cmd-\u{7f}", "cmd-\n", "shift-\t"] {
            assert!(Keystroke::parse(bad).is_err(), "{bad:?}");
        }
        let b = Keystroke::parse_for("mod-B", Platform::Mac).unwrap();
        assert_eq!(
            b,
            Keystroke::parse_for("mod-shift-b", Platform::Mac).unwrap()
        );
        let mut k = Keymap::empty(Platform::Mac);
        k.bind_str("mod-B", Command::SelectAll);
        let sent = Keystroke {
            key: "b".into(),
            cmd: true,
            ctrl: false,
            alt: false,
            shift: true,
        };
        assert_eq!(k.lookup(&sent), Some(&Command::SelectAll));
        let space = Keystroke {
            key: " ".into(),
            cmd: true,
            ..Keystroke::key(" ")
        };
        assert_eq!(space.to_string(), "cmd-space");
        assert!(Keystroke::parse(&space.to_string()).is_ok());
    }

    proptest::proptest! {
        #![proptest_config(proptest::test_runner::Config {
            rng_seed: proptest::test_runner::RngSeed::Fixed(0x7072_6f73_6566_7261),
            failure_persistence: Some(Box::new(
                proptest::test_runner::FileFailurePersistence::WithSource("proptest-regressions"),
            )),
            ..proptest::test_runner::Config::default()
        })]

        #[test]
        fn parsing_is_total_and_round_trips(
            s in proptest::prop_oneof![
                ".{0,12}",
                "((cmd|ctrl|alt|shift|mod|Cmd|SHIFT|meta|opt)-){0,4}([a-zA-Z0-9]|-|é|日|🇬🇧|enter|Tab|space|return|esc|del|pageup|)",
                "[-a ]{0,6}",
            ]
        ) {
            for platform in [None, Some(Platform::Mac), Some(Platform::Linux)] {
                let parsed = match platform {
                    None => Keystroke::parse(&s),
                    Some(p) => Keystroke::parse_for(&s, p),
                };
                if let Ok(ks) = parsed {
                    let printed = ks.to_string();
                    proptest::prop_assert_eq!(
                        Keystroke::parse(&printed).ok(),
                        Some(ks),
                        "{:?} printed {:?}", s, printed
                    );
                }
            }
        }
    }

    #[test]
    fn printable_keys() {
        assert_eq!(
            Keystroke::parse("a").unwrap().printable().as_deref(),
            Some("a")
        );
        assert_eq!(
            Keystroke::parse("shift-A").unwrap().printable().as_deref(),
            Some("A")
        );
        assert_eq!(
            Keystroke::parse("space").unwrap().printable().as_deref(),
            Some(" ")
        );
        assert_eq!(
            Keystroke::parse("é").unwrap().printable().as_deref(),
            Some("é")
        );
        assert_eq!(Keystroke::parse("cmd-a").unwrap().printable(), None);
        assert_eq!(Keystroke::parse("enter").unwrap().printable(), None);
    }

    #[test]
    fn layers_override_and_shadow() {
        let mut k = Keymap::defaults(Platform::Mac);
        assert_eq!(k.layer_names(), vec!["defaults"]);
        let bold = Keystroke::parse("cmd-b").unwrap();
        let italic = Keystroke::parse("cmd-i").unwrap();

        k.push_layer("plugin");
        k.bind(bold.clone(), Command::SelectAll);
        k.unbind(&italic);
        assert_eq!(k.lookup(&bold), Some(&Command::SelectAll));
        assert_eq!(k.lookup(&italic), None, "the shadow hides the default");
        assert!(!k.bindings().iter().any(|(ks, _)| *ks == italic));

        k.push_layer("modal");
        k.bind(bold.clone(), Command::Undo);
        assert_eq!(k.lookup(&bold), Some(&Command::Undo));
        assert_eq!(k.pop_layer().as_deref(), Some("modal"));
        assert_eq!(k.lookup(&bold), Some(&Command::SelectAll));
        assert_eq!(k.pop_layer().as_deref(), Some("plugin"));
        assert_eq!(
            k.lookup(&bold),
            Some(&Command::ToggleFormat(Mark::flag(builtin::BOLD)))
        );
        assert!(k.lookup(&italic).is_some(), "the shadow went with it");
        assert_eq!(k.pop_layer(), None, "the bottom layer stays");
    }

    #[test]
    fn the_bottom_layer_unbinds_and_rebinds_in_place() {
        let mut k = Keymap::defaults(Platform::Mac);
        let bold = Keystroke::parse("cmd-b").unwrap();
        assert!(k.unbind(&bold).is_some());
        assert_eq!(k.lookup(&bold), None);
        assert!(!k.bindings().iter().any(|(ks, _)| *ks == bold));
        k.bind(bold.clone(), Command::Undo);
        assert_eq!(k.lookup(&bold), Some(&Command::Undo));
    }

    #[test]
    fn defaults_resolve_mod_per_platform() {
        let mac = Keymap::defaults(Platform::Mac);
        assert_eq!(
            mac.lookup(&Keystroke::parse("cmd-b").unwrap()),
            Some(&Command::ToggleFormat(Mark::flag(builtin::BOLD)))
        );
        assert_eq!(mac.lookup(&Keystroke::parse("ctrl-b").unwrap()), None);
        let win = Keymap::defaults(Platform::Windows);
        assert_eq!(
            win.lookup(&Keystroke::parse("ctrl-b").unwrap()),
            Some(&Command::ToggleFormat(Mark::flag(builtin::BOLD)))
        );
        assert_eq!(
            win.lookup(&Keystroke::parse("ctrl-y").unwrap()),
            Some(&Command::Redo)
        );
        assert_eq!(
            win.lookup(&Keystroke::parse("ctrl-backspace").unwrap()),
            Some(&Command::DeleteBackward(Granularity::Word))
        );
    }
}
