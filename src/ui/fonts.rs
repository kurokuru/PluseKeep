use super::family;
use crate::i18n::Language;
use egui::{Context, FontData, FontDefinitions, FontFamily, RichText};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

enum FontBytes {
    #[cfg(windows)]
    Mapped(MappedFile),
    Owned(Vec<u8>),
}

impl FontBytes {
    fn open(path: &Path) -> Option<Self> {
        #[cfg(windows)]
        if let Some(mapped) = MappedFile::open(path) {
            return Some(Self::Mapped(mapped));
        }
        std::fs::read(path).ok().map(Self::Owned)
    }

    fn as_bytes(&self) -> &[u8] {
        match self {
            #[cfg(windows)]
            Self::Mapped(mapped) => mapped.as_bytes(),
            Self::Owned(bytes) => bytes,
        }
    }
}

#[cfg(windows)]
struct MappedFile {
    mapping: windows::Win32::Foundation::HANDLE,
    view: windows::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
}

#[cfg(windows)]
// SAFETY: The mapped view is read-only and stays valid for the lifetime of MappedFile.
unsafe impl Send for MappedFile {}
#[cfg(windows)]
// SAFETY: The mapped view is immutable and never modified after creation.
unsafe impl Sync for MappedFile {}

#[cfg(windows)]
impl MappedFile {
    fn open(path: &Path) -> Option<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows::{
            Win32::{
                Foundation::{CloseHandle, HANDLE},
                System::Memory::{CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY},
            },
            core::PCWSTR,
        };

        let file = std::fs::File::open(path).ok()?;
        let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
        if len == 0 {
            return None;
        }
        let mapping = unsafe {
            CreateFileMappingW(
                HANDLE(file.as_raw_handle()),
                None,
                PAGE_READONLY,
                0,
                0,
                PCWSTR::null(),
            )
        }
        .ok()?;
        let view = unsafe { MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0) };
        if view.Value.is_null() {
            let _ = unsafe { CloseHandle(mapping) };
            return None;
        }
        Some(Self { mapping, view, len })
    }

    fn as_bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.view.Value.cast::<u8>(), self.len) }
    }
}

#[cfg(windows)]
impl Drop for MappedFile {
    fn drop(&mut self) {
        use windows::Win32::{Foundation::CloseHandle, System::Memory::UnmapViewOfFile};
        let _ = unsafe { UnmapViewOfFile(self.view) };
        let _ = unsafe { CloseHandle(self.mapping) };
    }
}

struct CjkFont {
    language: Language,
    family: &'static str,
    system_files: &'static [&'static str],
    system_font: OnceLock<Option<FontBytes>>,
    fallback_name: &'static str,
    fallback: &'static [u8],
}

static LATIN_FALLBACK: &[u8] = include_bytes!("../../assets/fonts/ui-latin.otf");

static CJK_FONTS: [CjkFont; 4] = [
    CjkFont {
        language: Language::Japanese,
        family: "ui-ja",
        system_files: &["meiryo.ttc", "YuGothR.ttc", "msgothic.ttc"],
        system_font: OnceLock::new(),
        fallback_name: "fallback-ja",
        fallback: include_bytes!("../../assets/fonts/ui-ja.otf"),
    },
    CjkFont {
        language: Language::SimplifiedChinese,
        family: "ui-zh-hans",
        system_files: &["msyh.ttc", "simsun.ttc"],
        system_font: OnceLock::new(),
        fallback_name: "fallback-zh-hans",
        fallback: include_bytes!("../../assets/fonts/ui-zh-hans.otf"),
    },
    CjkFont {
        language: Language::TraditionalChinese,
        family: "ui-zh-hant",
        system_files: &["msjh.ttc", "mingliu.ttc"],
        system_font: OnceLock::new(),
        fallback_name: "fallback-zh-hant",
        fallback: include_bytes!("../../assets/fonts/ui-zh-hant.otf"),
    },
    CjkFont {
        language: Language::Korean,
        family: "ui-ko",
        system_files: &["malgun.ttf", "gulim.ttc"],
        system_font: OnceLock::new(),
        fallback_name: "fallback-ko",
        fallback: include_bytes!("../../assets/fonts/ui-ko.otf"),
    },
];

pub(super) fn configure(ctx: &Context, language: Language, system_language: Language) {
    static LATIN_FONTS: OnceLock<[Option<FontBytes>; 2]> = OnceLock::new();
    static MONOSPACE_FONT: OnceLock<Option<FontBytes>> = OnceLock::new();
    let directory = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("Fonts");
    let read = |file: &str| FontBytes::open(&directory.join(file));
    let latin = LATIN_FONTS.get_or_init(|| ["segoeui.ttf", "segoeuib.ttf"].map(read));
    let monospace =
        MONOSPACE_FONT.get_or_init(|| ["consola.ttf", "lucon.ttf"].iter().find_map(|file| read(file)));
    // Use the system locale for device names as well as the app locale for interface text.
    // Load full CJK fonts only as needed. The bundled subsets cover the language picker.
    let installed_cjk = CJK_FONTS
        .iter()
        .filter(|font| font.language == language || font.language == system_language)
        .filter_map(|font| {
            let bytes = font
                .system_font
                .get_or_init(|| font.system_files.iter().find_map(|file| read(file)))
                .as_ref()?
                .as_bytes();
            Some((font.family, bytes))
        });
    let system_fonts = ["regular", "bold"]
        .into_iter()
        .zip(latin.iter().map(|entry| entry.as_ref().map(FontBytes::as_bytes)))
        .chain(std::iter::once((
            "monospace",
            monospace.as_ref().map(FontBytes::as_bytes),
        )))
        .filter_map(|(name, bytes)| Some((name, bytes?)))
        .chain(installed_cjk);
    ctx.set_fonts(definitions(language, system_language, system_fonts));
}

fn definitions(
    language: Language,
    system_language: Language,
    system_fonts: impl IntoIterator<Item = (&'static str, &'static [u8])>,
) -> FontDefinitions {
    let mut fonts = FontDefinitions::empty();
    for (name, bytes) in system_fonts {
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    }
    for font in &CJK_FONTS {
        fonts.font_data.insert(
            font.fallback_name.into(),
            Arc::new(FontData::from_static(font.fallback)),
        );
    }
    fonts.font_data.insert(
        "fallback-latin".into(),
        Arc::new(FontData::from_static(LATIN_FALLBACK)),
    );

    let fallbacks = |prefer: &[&str], language| {
        let cjk = CJK_FONTS
            .iter()
            .find(|font| font.language == language)
            .into_iter()
            .chain(
                CJK_FONTS
                    .iter()
                    .find(|font| font.language != language && font.language == system_language),
            )
            .chain(
                CJK_FONTS
                    .iter()
                    .filter(|font| font.language != language && font.language != system_language),
            );
        prefer
            .iter()
            .copied()
            .chain(cjk.flat_map(|font| [font.family, font.fallback_name]))
            .chain(std::iter::once("fallback-latin"))
            .filter(|name| fonts.font_data.contains_key(*name))
            .map(str::to_owned)
            .collect()
    };
    let mut localized = vec![
        (FontFamily::Proportional, fallbacks(&["regular"], language)),
        (family("heading"), fallbacks(&["bold", "regular"], language)),
        (family("metric"), fallbacks(&["bold", "regular"], language)),
        (
            FontFamily::Monospace,
            fallbacks(&["monospace", "regular"], language),
        ),
    ];
    localized.extend(CJK_FONTS.iter().map(|font| {
        (
            family(font.family),
            fallbacks(&["regular"], font.language),
        )
    }));
    fonts.families.extend(localized);
    fonts
}

pub(super) fn language_label(preference: Language, language: Language) -> RichText {
    let label = RichText::new(preference.choice_label(language));
    if let Some(font) = CJK_FONTS.iter().find(|font| font.language == preference) {
        label.family(family(font.family))
    } else {
        label
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::ALL_TEXT;
    use egui::{FontId, RawInput};

    #[test]
    fn bundled_fonts_cover_all_translations_without_installed_fonts() {
        assert!(FontDefinitions::builtin_font_names().is_empty());
        let ascii: String = (' '..='~').collect();
        for language in Language::CHOICES {
            let ctx = Context::default();
            ctx.set_fonts(definitions(language, Language::English, []));
            let _ = ctx.run(RawInput::default(), |ctx| {
                ctx.fonts_mut(|fonts| {
                    let monospace = FontId::monospace(14.0);
                    let heading = FontId::new(14.0, family("heading"));
                    let metric = FontId::new(14.0, family("metric"));
                    assert!(fonts.has_glyphs(&monospace, &ascii));
                    assert!(fonts.has_glyphs(&monospace, "•"));
                    assert!(fonts.has_glyphs(&heading, "0123456789"));
                    assert!(fonts.has_glyphs(&metric, "0123456789"));
                    for &text in ALL_TEXT {
                        let label = language.text(text);
                        assert!(
                            fonts.has_glyphs(&FontId::proportional(14.0), label),
                            "{language:?}: {label}"
                        );
                        assert!(
                            fonts.has_glyphs(&monospace, label),
                            "{language:?} monospace: {label}"
                        );
                        assert!(
                            fonts.has_glyphs(&heading, label),
                            "{language:?} heading: {label}"
                        );
                        assert!(
                            fonts.has_glyphs(&metric, label),
                            "{language:?} metric: {label}"
                        );
                    }
                    for choice in Language::CHOICES {
                        let label = choice.choice_label(language);
                        let family = CJK_FONTS
                            .iter()
                            .find(|font| font.language == choice)
                            .map_or(FontFamily::Proportional, |font| family(font.family));
                        assert!(
                            fonts.has_glyphs(&FontId::new(14.0, family), label),
                            "{label}"
                        );
                    }
                });
            });
        }
    }
}
