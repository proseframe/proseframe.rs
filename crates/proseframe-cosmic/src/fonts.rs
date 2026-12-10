use std::path::{Path, PathBuf};
use std::sync::Arc;

use cosmic_text::FontSystem;
use cosmic_text::fontdb::{Database, Source, Style};
use proseframe::view::fonts::{FontRegistry, FontWeight};
use proseframe::view::typography::Typography;

pub struct LoadedFonts {
    pub system: FontSystem,
    pub registry: FontRegistry,
    pub files: Vec<String>,
    pub errors: Vec<String>,
    pub families: Vec<String>,
}

impl LoadedFonts {
    pub fn has_family(&self, family: &str) -> bool {
        self.families.iter().any(|f| f.eq_ignore_ascii_case(family))
    }
}

pub fn load_fonts(paths: &[PathBuf], default_family: &str) -> LoadedFonts {
    let mut db = Database::new();
    let mut registry = FontRegistry::new();
    let mut files = Vec::new();
    let mut errors = Vec::new();
    for path in paths {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => Arc::<[u8]>::from(bytes),
            Err(e) => {
                errors.push(format!("{}: {e}", path.display()));
                continue;
            }
        };
        let before = db.len();
        db.load_font_source(Source::Binary(Arc::new(bytes.to_vec())));
        if db.len() == before {
            errors.push(format!("{}: no face in the file", path.display()));
            continue;
        }
        files.push(path.display().to_string());
        for face in db.faces().skip(before) {
            let family = face
                .families
                .first()
                .map(|(name, _)| name.clone())
                .unwrap_or_default();
            registry.add(
                family,
                FontWeight(f32::from(face.weight.0)),
                face.style != Style::Normal,
                bytes.clone(),
            );
        }
    }
    let mut families: Vec<String> = db
        .faces()
        .flat_map(|f| f.families.iter().map(|(name, _)| name.clone()))
        .collect();
    families.sort();
    families.dedup();
    db.set_serif_family(default_family);
    db.set_sans_serif_family(default_family);
    db.set_monospace_family(default_family);
    db.set_cursive_family(default_family);
    db.set_fantasy_family(default_family);
    LoadedFonts {
        system: FontSystem::new_with_locale_and_db("en-US".to_owned(), db),
        registry,
        files,
        errors,
        families,
    }
}

pub const READING_FAMILY: &str = "Noto Serif";
pub const MONO_FAMILY: &str = "Noto Sans Mono";

pub fn reading_family_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/fonts")
}

pub fn reading_family_files() -> Vec<PathBuf> {
    let dir = reading_family_dir();
    [
        "NotoSerif-Regular.ttf",
        "NotoSerif-Italic.ttf",
        "NotoSerif-Bold.ttf",
        "NotoSerif-BoldItalic.ttf",
        "NotoSansMono-Regular.ttf",
        "NotoSansMono-Bold.ttf",
    ]
    .iter()
    .map(|name| dir.join(name))
    .collect()
}

pub fn typography_for(fonts: &LoadedFonts, mono_family: Option<&str>) -> Typography {
    let reading = if fonts.has_family(READING_FAMILY) {
        READING_FAMILY
    } else {
        fonts
            .families
            .first()
            .map(String::as_str)
            .unwrap_or(READING_FAMILY)
    };
    let mono = match mono_family {
        Some(family) => family,
        None if fonts.has_family(MONO_FAMILY) => MONO_FAMILY,
        None => reading,
    };
    let mut typography = Typography::with_family(reading, None);
    typography.mono_family = mono.to_owned();
    typography
}
