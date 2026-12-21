//! Offline-First Translation Engine (`TranslationService`):
//! - Unicode script + Latin trigram language auto-detector with Mozilla code normalization.
//! - Pluggable dynamic offline Bergamot NMT FFI loader (`LoadLibraryW` / `GetProcAddress` on Windows)
//!   running on a dedicated 16 MiB stack thread with English-pivot routing and zero hard crash if absent.
//! - Seamless LLM fallback translation using the active AI provider when Bergamot is unavailable.
//! - 60-entry bounded `moka` translation cache + SHA-256 language pack verifier.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use moka::sync::Cache;
use regex::Regex;
use ring::digest::{Context, SHA256};
use tokio_util::sync::CancellationToken;

use poolb_core::crypto::blake3_hex;
use poolb_core::ipc::TranslateMessageRequest;
use poolb_core::{
    LanguagePack, MailStore, PoolbError, PoolbResult, SettingsStore,
    TranslationEngine, TranslationResult,
};

use crate::providers::{LlmMessage, LlmRequest, LlmRouter, ToolChoice};
use crate::shield::{extract_readable_body, is_message_otp_shielded, truncate_chars};

const TRANSLATION_CACHE_CAPACITY: u64 = 60;
const BERGAMOT_STACK_SIZE: usize = 16 * 1024 * 1024; // 16 MiB required by Marian NMT on Windows

/// Traditional Chinese indicator characters used to distinguish `zh-Hant` from `zh-Hans`.
const TRADITIONAL_HAN_CHARS: &[char] = &[
    '體', '國', '學', '會', '說', '這', '個', '為', '時', '來', '點', '對', '開', '關', '問', '題',
    '經', '發', '現', '應', '該', '還', '讓', '給', '請', '謝', '嗎', '麼', '與', '從', '後', '裡',
    '邊', '電', '郵', '件', '訊', '息', '資', '料', '檔', '案',
];

static RE_CJK_PUNCT_SPACE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([.!?…])([A-ZÀ-ÖØ-Þ¿¡])").expect("valid CJK spacing regex"));

/// Language detection result.
#[derive(Debug, Clone, PartialEq)]
pub struct DetectedLanguage {
    pub code: String,
    pub confidence: f32,
}

/// Normalizes ISO/CLD2 language tags into Mozilla Bergamot canonical codes.
#[must_use]
pub fn normalize_language_code(raw: &str) -> String {
    let trimmed = raw.trim().replace('_', "-");
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "iw" => "he".to_string(),
        "jw" => "jv".to_string(),
        "no" | "nn" | "nb-no" => "nb".to_string(),
        "zh-tw" | "zh-hk" | "zh-mo" | "zh-hant" => "zh-Hant".to_string(),
        "zh" | "zh-cn" | "zh-sg" | "zh-hans" => "zh-Hans".to_string(),
        _ => lower.split('-').next().unwrap_or("en").to_string(),
    }
}

/// Pure-Rust Unicode script + Latin word/trigram language detector (zero FFI dependencies).
#[must_use]
pub fn detect_language(text: &str) -> DetectedLanguage {
    let sample = truncate_chars(text.trim(), 4000);
    if sample.is_empty() {
        return DetectedLanguage {
            code: "en".to_string(),
            confidence: 0.0,
        };
    }

    let mut total_letters = 0usize;
    let mut hiragana_katakana = 0usize;
    let mut hangul = 0usize;
    let mut han = 0usize;
    let mut trad_han = 0usize;
    let mut greek = 0usize;
    let mut hebrew = 0usize;
    let mut thai = 0usize;
    let mut arabic = 0usize;
    let mut cyrillic = 0usize;
    let mut ukrainian_chars = 0usize;
    let mut devanagari = 0usize;

    for ch in sample.chars() {
        if !ch.is_alphabetic() {
            continue;
        }
        total_letters += 1;
        match ch as u32 {
            0x3040..=0x30FF => hiragana_katakana += 1,
            0xAC00..=0xD7AF | 0x1100..=0x11FF => hangul += 1,
            0x4E00..=0x9FFF | 0x3400..=0x4DBF => {
                han += 1;
                if TRADITIONAL_HAN_CHARS.contains(&ch) {
                    trad_han += 1;
                }
            }
            0x0370..=0x03FF => greek += 1,
            0x0590..=0x05FF => hebrew += 1,
            0x0E00..=0x0E7F => thai += 1,
            0x0600..=0x06FF => arabic += 1,
            0x0400..=0x04FF => {
                cyrillic += 1;
                if matches!(ch, 'ї' | 'Ї' | 'є' | 'Є' | 'ґ' | 'Ґ' | 'і' | 'І') {
                    ukrainian_chars += 1;
                }
            }
            0x0900..=0x097F => devanagari += 1,
            _ => {}
        }
    }

    if total_letters == 0 {
        return DetectedLanguage {
            code: "en".to_string(),
            confidence: 0.0,
        };
    }

    let ratio = |n: usize| (n as f32) / (total_letters as f32);

    // Non-Latin scripts (>= 50% majority, or Japanese Hiragana/Katakana + Kanji)
    if hiragana_katakana > 0 && ratio(hiragana_katakana + han) >= 0.45 {
        return DetectedLanguage {
            code: "ja".to_string(),
            confidence: ratio(hiragana_katakana + han).min(0.99),
        };
    }
    if ratio(hangul) >= 0.45 {
        return DetectedLanguage {
            code: "ko".to_string(),
            confidence: ratio(hangul).min(0.99),
        };
    }
    if ratio(han) >= 0.45 {
        let code = if trad_han * 10 >= han.max(1) {
            "zh-Hant"
        } else {
            "zh-Hans"
        };
        return DetectedLanguage {
            code: code.to_string(),
            confidence: ratio(han).min(0.98),
        };
    }
    if ratio(greek) >= 0.50 {
        return DetectedLanguage {
            code: "el".to_string(),
            confidence: ratio(greek).min(0.99),
        };
    }
    if ratio(hebrew) >= 0.50 {
        return DetectedLanguage {
            code: "he".to_string(),
            confidence: ratio(hebrew).min(0.99),
        };
    }
    if ratio(thai) >= 0.50 {
        return DetectedLanguage {
            code: "th".to_string(),
            confidence: ratio(thai).min(0.99),
        };
    }
    if ratio(arabic) >= 0.50 {
        return DetectedLanguage {
            code: "ar".to_string(),
            confidence: ratio(arabic).min(0.99),
        };
    }
    if ratio(devanagari) >= 0.50 {
        return DetectedLanguage {
            code: "hi".to_string(),
            confidence: ratio(devanagari).min(0.99),
        };
    }
    if ratio(cyrillic) >= 0.50 {
        let code = if ukrainian_chars > 0 { "uk" } else { "ru" };
        return DetectedLanguage {
            code: code.to_string(),
            confidence: ratio(cyrillic).min(0.98),
        };
    }

    // Latin-script language detection via high-frequency word + character trigram scoring
    detect_latin_language(sample)
}

fn detect_latin_language(sample: &str) -> DetectedLanguage {
    let lower = sample.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphabetic() && c != '\'')
        .filter(|w| !w.is_empty())
        .collect();

    let profiles: [(&str, &[&str], &[&str]); 8] = [
        (
            "en",
            &[
                "the", "and", "you", "for", "that", "with", "this", "have", "from", "your", "are",
                "will", "please", "thanks", "meeting", "tomorrow",
            ],
            &["the", "ing", "and", "ion", "tio", "ent", "for", "you"],
        ),
        (
            "es",
            &[
                "que", "los", "las", "para", "por", "con", "una", "del", "como", "hola", "gracias",
                "este", "esta", "pero", "sobre", "reunión", "mañana",
            ],
            &["que", "ión", "ent", "los", "las", "est", "par", "con"],
        ),
        (
            "fr",
            &[
                "les", "des", "que", "pour", "dans", "une", "avec", "sur", "pas", "bonjour",
                "merci", "vous", "nous", "être", "cette", "demain",
            ],
            &["ent", "les", "que", "ion", "des", "our", "ous", "ait"],
        ),
        (
            "de",
            &[
                "und", "die", "der", "das", "für", "mit", "ist", "ich", "nicht", "sie", "wir",
                "hallo", "danke", "bitte", "haben", "eine", "morgen",
            ],
            &["ein", "ich", "sch", "und", "der", "die", "cht", "ung"],
        ),
        (
            "it",
            &[
                "che", "per", "con", "una", "del", "della", "sono", "ciao", "grazie", "questo",
                "questa", "anche", "come", "tutti", "domani",
            ],
            &["che", "zio", "per", "ent", "ell", "ato", "con", "gli"],
        ),
        (
            "pt",
            &[
                "que", "para", "com", "uma", "dos", "das", "não", "olá", "obrigado", "obrigada",
                "por", "como", "mais", "este", "amanhã", "você",
            ],
            &["que", "ção", "ent", "par", "com", "est", "dos", "não"],
        ),
        (
            "nl",
            &[
                "het", "een", "van", "dat", "niet", "voor", "met", "zijn", "ook", "naar", "hallo",
                "bedankt", "graag", "morgen", "deze",
            ],
            &["een", "van", "het", "ing", "ver", "oor", "ijk", "aar"],
        ),
        (
            "pl",
            &[
                "nie", "się", "jest", "dla", "jak", "ale", "cześć", "dziękuję", "proszę", "tego",
                "będzie", "można", "przez", "jutro",
            ],
            &["nie", "prz", "sze", "cze", "eni", "owi", "dzi", "ści"],
        ),
    ];

    let mut scores: HashMap<&str, f32> = HashMap::new();
    for (lang, common_words, trigrams) in profiles {
        let mut s = 0.0f32;
        for w in &words {
            if common_words.contains(w) {
                s += 3.0;
            }
        }
        for tri in trigrams {
            if lower.contains(tri) {
                s += 1.0;
            }
        }
        scores.insert(lang, s);
    }

    let mut ranked: Vec<(&str, f32)> = scores.into_iter().collect();
    ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    let (best_lang, best_score) = ranked.first().copied().unwrap_or(("en", 0.0));
    let second_score = ranked.get(1).map_or(0.0, |x| x.1);
    let confidence = if best_score <= 0.0 {
        0.35
    } else {
        let margin = (best_score - second_score) / best_score.max(1.0);
        (0.55 + 0.43 * margin).clamp(0.50, 0.98)
    };

    DetectedLanguage {
        code: best_lang.to_string(),
        confidence,
    }
}

/// Inserts missing spaces after sentence-ending punctuation when translating CJK into spaced scripts.
#[must_use]
pub fn fix_cjk_spacing(source_lang: &str, text: &str) -> String {
    if matches!(source_lang, "zh-Hans" | "zh-Hant" | "ja") {
        RE_CJK_PUNCT_SPACE.replace_all(text, "$1 $2").into_owned()
    } else {
        text.to_string()
    }
}

/// Verifies a downloaded offline translation model file's exact byte size and SHA-256 hex digest.
pub fn verify_model_file_sha256(
    path: &Path,
    expected_size: u64,
    expected_sha256_hex: &str,
) -> PoolbResult<bool> {
    let bytes = std::fs::read(path)?;
    if bytes.len() as u64 != expected_size {
        return Ok(false);
    }
    let mut ctx = Context::new(&SHA256);
    ctx.update(&bytes);
    let digest = ctx.finish();
    let mut actual_hex = String::with_capacity(64);
    for b in digest.as_ref() {
        actual_hex.push_str(&format!("{b:02x}"));
    }
    Ok(actual_hex.eq_ignore_ascii_case(expected_sha256_hex.trim()))
}

// ---------------------------------------------------------------------------
// Pluggable Dynamic Bergamot FFI Loader (Optional, Zero Crash if Absent)
// ---------------------------------------------------------------------------

type FnModelCreate = unsafe extern "C" fn(*const c_char, *const c_char, *mut *mut c_char) -> *mut c_void;
type FnModelDestroy = unsafe extern "C" fn(*mut c_void);
type FnTranslate = unsafe extern "C" fn(
    *mut c_void,
    *const *const c_char,
    usize,
    c_int,
    *mut *mut c_char,
    *mut *mut c_char,
) -> c_int;
type FnPivot = unsafe extern "C" fn(
    *mut c_void,
    *mut c_void,
    *const *const c_char,
    usize,
    c_int,
    *mut *mut c_char,
    *mut *mut c_char,
) -> c_int;
type FnFree = unsafe extern "C" fn(*mut c_char);

/// Dynamically loaded Bergamot C ABI function table (present only if user installs the DLL).
#[cfg(windows)]
struct BergamotLibrary {
    _module: windows::Win32::Foundation::HMODULE,
    model_create: FnModelCreate,
    model_destroy: FnModelDestroy,
    translate: FnTranslate,
    pivot: FnPivot,
    free: FnFree,
}

#[cfg(windows)]
unsafe impl Send for BergamotLibrary {}
#[cfg(windows)]
unsafe impl Sync for BergamotLibrary {}

#[cfg(windows)]
impl Drop for BergamotLibrary {
    fn drop(&mut self) {
        use windows::Win32::Foundation::FreeLibrary;
        unsafe {
            let _ = FreeLibrary(self._module);
        }
    }
}

#[cfg(windows)]
impl BergamotLibrary {
    /// Attempts to dynamically load `poolb_bergamot.dll` (or `bergamot.dll`).
    /// Returns `None` cleanly without crashing if the library is not installed.
    fn try_load(dll_path: &Path) -> Option<Self> {
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        use windows::core::{PCSTR, PCWSTR};

        if !dll_path.is_file() {
            return None;
        }
        let wide: Vec<u16> = dll_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let module = unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) }.ok()?;

        unsafe fn resolve<T>(
            module: windows::Win32::Foundation::HMODULE,
            primary: &[u8],
            fallback: &[u8],
        ) -> Option<T> {
            let sym = unsafe { GetProcAddress(module, PCSTR(primary.as_ptr())) }
                .or_else(|| unsafe { GetProcAddress(module, PCSTR(fallback.as_ptr())) })?;
            Some(unsafe { std::mem::transmute_copy(&sym) })
        }

        let model_create = (unsafe {
            resolve::<FnModelCreate>(
                module,
                b"poolb_bergamot_model_create\0",
                b"bloop_bergamot_model_create\0",
            )
        })?;
        let model_destroy = (unsafe {
            resolve::<FnModelDestroy>(
                module,
                b"poolb_bergamot_model_destroy\0",
                b"bloop_bergamot_model_destroy\0",
            )
        })?;
        let translate = (unsafe {
            resolve::<FnTranslate>(
                module,
                b"poolb_bergamot_translate\0",
                b"bloop_bergamot_translate\0",
            )
        })?;
        let pivot = (unsafe {
            resolve::<FnPivot>(
                module,
                b"poolb_bergamot_pivot\0",
                b"bloop_bergamot_pivot\0",
            )
        })?;
        let free = (unsafe {
            resolve::<FnFree>(module, b"poolb_bergamot_free\0", b"bloop_bergamot_free\0")
        })?;

        Some(Self {
            _module: module,
            model_create,
            model_destroy,
            translate,
            pivot,
            free,
        })
    }

    fn translate_with_models(
        &self,
        first_dir: &Path,
        second_dir: Option<&Path>,
        text: &str,
        is_html: bool,
    ) -> Result<String, String> {
        let first_yaml = build_marian_config_yaml(first_dir)?;
        let c_first_yaml = CString::new(first_yaml).map_err(|e| e.to_string())?;
        let c_first_dir = CString::new(first_dir.to_string_lossy().as_ref())
            .map_err(|e| e.to_string())?;
        let c_text = CString::new(text).map_err(|e| e.to_string())?;

        let mut err_ptr: *mut c_char = std::ptr::null_mut();
        let m1 = unsafe { (self.model_create)(c_first_yaml.as_ptr(), c_first_dir.as_ptr(), &mut err_ptr) };
        if m1.is_null() {
            let msg = consume_c_error(self.free, err_ptr);
            return Err(format!("Bergamot model_create failed: {msg}"));
        }

        let m2 = if let Some(dir2) = second_dir {
            let second_yaml = build_marian_config_yaml(dir2)?;
            let c_second_yaml = CString::new(second_yaml).map_err(|e| e.to_string())?;
            let c_second_dir =
                CString::new(dir2.to_string_lossy().as_ref()).map_err(|e| e.to_string())?;
            let mut err2: *mut c_char = std::ptr::null_mut();
            let ptr = unsafe {
                (self.model_create)(c_second_yaml.as_ptr(), c_second_dir.as_ptr(), &mut err2)
            };
            if ptr.is_null() {
                unsafe { (self.model_destroy)(m1) };
                let msg = consume_c_error(self.free, err2);
                return Err(format!("Bergamot pivot model_create failed: {msg}"));
            }
            ptr
        } else {
            std::ptr::null_mut()
        };

        let texts = [c_text.as_ptr()];
        let mut out_results: [*mut c_char; 1] = [std::ptr::null_mut()];
        let mut call_err: *mut c_char = std::ptr::null_mut();

        let rc = if m2.is_null() {
            unsafe {
                (self.translate)(
                    m1,
                    texts.as_ptr(),
                    1,
                    c_int::from(is_html),
                    out_results.as_mut_ptr(),
                    &mut call_err,
                )
            }
        } else {
            unsafe {
                (self.pivot)(
                    m1,
                    m2,
                    texts.as_ptr(),
                    1,
                    c_int::from(is_html),
                    out_results.as_mut_ptr(),
                    &mut call_err,
                )
            }
        };

        unsafe {
            (self.model_destroy)(m1);
            if !m2.is_null() {
                (self.model_destroy)(m2);
            }
        }

        if rc != 0 || out_results[0].is_null() {
            let msg = consume_c_error(self.free, call_err);
            return Err(format!("Bergamot translate failed (rc={rc}): {msg}"));
        }

        let translated = unsafe { CStr::from_ptr(out_results[0]) }
            .to_string_lossy()
            .into_owned();
        unsafe { (self.free)(out_results[0]) };
        Ok(translated)
    }
}

#[cfg(windows)]
fn consume_c_error(free_fn: FnFree, ptr: *mut c_char) -> String {
    if ptr.is_null() {
        return "unknown native error".to_string();
    }
    let msg = unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned();
    unsafe { free_fn(ptr) };
    msg
}

#[cfg(windows)]
fn build_marian_config_yaml(model_dir: &Path) -> Result<String, String> {
    let entries = std::fs::read_dir(model_dir).map_err(|e| e.to_string())?;
    let mut model_file = None;
    let mut src_vocab = None;
    let mut trg_vocab = None;
    let mut shared_vocab = None;
    let mut lex_file = None;

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".bin") && lower.contains("model") {
            model_file = Some(name);
        } else if lower.contains("srcvocab") {
            src_vocab = Some(name);
        } else if lower.contains("trgvocab") {
            trg_vocab = Some(name);
        } else if lower.contains("vocab") {
            shared_vocab = Some(name);
        } else if lower.contains("lex") {
            lex_file = Some(name);
        }
    }

    let model = model_file.ok_or_else(|| "missing Bergamot model .bin file".to_string())?;
    let (v1, v2) = match (src_vocab, trg_vocab, shared_vocab) {
        (Some(s), Some(t), _) => (s, t),
        (_, _, Some(v)) => (v.clone(), v),
        _ => return Err("missing Bergamot vocab file".to_string()),
    };

    let precision = if model.to_ascii_lowercase().contains("alphas") {
        "int8shiftAlphaAll"
    } else {
        "int8shiftAll"
    };

    let mut yaml = format!(
        "models: [{model}]\n\
         vocabs: [{v1}, {v2}]\n\
         beam-size: 1\n\
         normalize: 1.0\n\
         word-penalty: 0\n\
         max-length-break: 128\n\
         mini-batch-words: 1024\n\
         workspace: 128\n\
         max-length-factor: 2.0\n\
         skip-cost: true\n\
         cpu-threads: 0\n\
         quiet: true\n\
         quiet-translation: true\n\
         gemm-precision: {precision}\n\
         alignment: soft\n"
    );
    if let Some(lex) = lex_file {
        yaml.push_str(&format!("shortlist: [{lex}, false]\n"));
    }
    Ok(yaml)
}

/// Offline-first translation service with optional Bergamot FFI and seamless LLM fallback.
pub struct TranslationService {
    router: Arc<LlmRouter>,
    mail_store: Arc<dyn MailStore>,
    settings_store: Arc<dyn SettingsStore>,
    models_root: PathBuf,
    #[cfg(windows)]
    bergamot: Option<Arc<BergamotLibrary>>,
    bergamot_gate: Arc<Mutex<()>>,
    cache: Cache<String, TranslationResult>,
}

impl TranslationService {
    #[must_use]
    pub fn new(
        router: Arc<LlmRouter>,
        mail_store: Arc<dyn MailStore>,
        settings_store: Arc<dyn SettingsStore>,
        models_root: Option<PathBuf>,
    ) -> Self {
        let root = models_root.unwrap_or_else(default_translation_models_dir);

        #[cfg(windows)]
        let bergamot = {
            let candidates = [
                root.join("poolb_bergamot.dll"),
                root.join("bergamot.dll"),
                std::env::current_exe()
                    .ok()
                    .and_then(|p| p.parent().map(|d| d.join("poolb_bergamot.dll")))
                    .unwrap_or_default(),
            ];
            candidates
                .iter()
                .find_map(|p| BergamotLibrary::try_load(p))
                .map(Arc::new)
        };

        let cache = Cache::builder()
            .max_capacity(TRANSLATION_CACHE_CAPACITY)
            .build();

        Self {
            router,
            mail_store,
            settings_store,
            models_root: root,
            #[cfg(windows)]
            bergamot,
            bergamot_gate: Arc::new(Mutex::new(())),
            cache,
        }
    }

    /// Returns `true` if the optional offline Bergamot native library is loaded.
    #[must_use]
    pub fn has_offline_bergamot(&self) -> bool {
        #[cfg(windows)]
        {
            self.bergamot.is_some()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// Lists supported offline language packs and whether each pack is installed locally.
    #[must_use]
    pub fn list_language_packs(&self) -> Vec<LanguagePack> {
        let catalog: [(&str, &str, u64); 16] = [
            ("es", "Spanish", 36_000_000),
            ("fr", "French", 38_000_000),
            ("de", "German", 39_000_000),
            ("it", "Italian", 35_000_000),
            ("pt", "Portuguese", 35_000_000),
            ("nl", "Dutch", 34_000_000),
            ("pl", "Polish", 37_000_000),
            ("ru", "Russian", 42_000_000),
            ("uk", "Ukrainian", 40_000_000),
            ("ja", "Japanese", 48_000_000),
            ("ko", "Korean", 46_000_000),
            ("zh-Hans", "Chinese (Simplified)", 49_000_000),
            ("zh-Hant", "Chinese (Traditional)", 49_000_000),
            ("ar", "Arabic", 41_000_000),
            ("tr", "Turkish", 36_000_000),
            ("sv", "Swedish", 33_000_000),
        ];

        catalog
            .into_iter()
            .map(|(code, name, size_bytes)| {
                let to_en = self.models_root.join(format!("{code}-en"));
                let from_en = self.models_root.join(format!("en-{code}"));
                let downloaded = to_en.is_dir() && from_en.is_dir();
                LanguagePack {
                    code: code.to_string(),
                    name: name.to_string(),
                    size_bytes,
                    version: "1.0".to_string(),
                    downloaded,
                    downloading: false,
                    progress_percent: None,
                }
            })
            .collect()
    }

    /// Translates an email message using offline Bergamot when installed, falling back seamlessly
    /// to the active AI provider when `req.allow_ai_fallback` (or `settings.translation.allow_ai_fallback`) is enabled.
    pub async fn translate_message(
        &self,
        req: &TranslateMessageRequest,
        cancel: &CancellationToken,
    ) -> PoolbResult<TranslationResult> {
        let msg = self
            .mail_store
            .get_message(&req.message_id)
            .await?
            .ok_or_else(|| PoolbError::NotFound(format!("message {}", req.message_id)))?;

        if is_message_otp_shielded(&msg) {
            return Err(PoolbError::PermissionDenied(
                "Sign-in and verification emails are shielded from AI translation.".to_string(),
            ));
        }

        let target = normalize_language_code(&req.target_language);
        let is_html = msg
            .sanitized_html
            .as_deref()
            .is_some_and(|h| !h.trim().is_empty());
        let plain_body = extract_readable_body(&msg, 24_000);
        let source_content = if is_html {
            msg.sanitized_html.clone().unwrap_or_else(|| plain_body.clone())
        } else {
            plain_body.clone()
        };

        let detected = detect_language(&plain_body);
        let cache_key = format!(
            "{target}:{}:{}",
            source_content.len(),
            blake3_hex(source_content.as_bytes())
        );
        if let Some(mut hit) = self.cache.get(&cache_key) {
            hit.cached = true;
            return Ok(hit);
        }

        // Same language -> return immediately with zero network/model work
        if detected.code.eq_ignore_ascii_case(&target) {
            let res = TranslationResult {
                source_language: detected.code,
                target_language: target,
                detected_confidence: detected.confidence,
                translated_html: is_html.then_some(source_content.clone()),
                translated_text: Some(plain_body),
                engine: TranslationEngine::OfflineBergamot,
                cached: false,
            };
            self.cache.insert(cache_key, res.clone());
            return Ok(res);
        }

        // Tier A: Try offline Bergamot DLL + installed language packs on a 16 MiB stack thread
        if let Some(translated) = self
            .try_translate_offline(&detected.code, &target, &source_content, is_html)
            .await?
        {
            let fixed = fix_cjk_spacing(&detected.code, &translated);
            let res = TranslationResult {
                source_language: detected.code,
                target_language: target,
                detected_confidence: detected.confidence,
                translated_html: is_html.then_some(fixed.clone()),
                translated_text: (!is_html).then_some(fixed),
                engine: TranslationEngine::OfflineBergamot,
                cached: false,
            };
            self.cache.insert(cache_key, res.clone());
            return Ok(res);
        }

        // Tier B: Seamless LLM fallback using active AI provider
        let settings = self.settings_store.load_settings().await?;
        if !req.allow_ai_fallback && !settings.translation.allow_ai_fallback {
            return Err(PoolbError::NotFound(format!(
                "Offline translation pack for {} -> {} is not installed, and AI fallback is disabled.",
                detected.code, target
            )));
        }

        let resolved = self.router.resolve_provider(&settings, None, None).await?;
        let system = if is_html {
            format!(
                "You translate HTML emails accurately into language code `{target}`. \
                 Preserve all HTML tags, attributes, links, and formatting verbatim; translate ONLY visible text nodes. \
                 Output ONLY the translated HTML with no explanation."
            )
        } else {
            format!(
                "You translate emails accurately into language code `{target}`. \
                 Preserve paragraph breaks, names, numbers, and links. Output ONLY the translated text with no explanation."
            )
        };

        let llm_req = LlmRequest {
            system: Some(system),
            messages: vec![LlmMessage::user(truncate_chars(&source_content, 24_000))],
            tools: Vec::new(),
            tool_choice: ToolChoice::None,
            max_tokens: Some(4096),
            temperature: Some(0.1),
            round: 0,
        };

        let resp = self
            .router
            .stream_chat(&resolved, &llm_req, None, None, cancel)
            .await?;
        let translated = fix_cjk_spacing(&detected.code, resp.text.trim());

        let res = TranslationResult {
            source_language: detected.code,
            target_language: target,
            detected_confidence: detected.confidence,
            translated_html: is_html.then_some(translated.clone()),
            translated_text: (!is_html).then_some(translated),
            engine: TranslationEngine::AiFallback,
            cached: false,
        };
        self.cache.insert(cache_key, res.clone());
        Ok(res)
    }

    async fn try_translate_offline(
        &self,
        from: &str,
        to: &str,
        content: &str,
        is_html: bool,
    ) -> PoolbResult<Option<String>> {
        #[cfg(windows)]
        {
            let Some(lib) = self.bergamot.clone() else {
                return Ok(None);
            };

            let (dir1, dir2) = if from != "en" && to != "en" {
                let d1 = self.models_root.join(format!("{from}-en"));
                let d2 = self.models_root.join(format!("en-{to}"));
                if !d1.is_dir() || !d2.is_dir() {
                    return Ok(None);
                }
                (d1, Some(d2))
            } else {
                let d1 = self.models_root.join(format!("{from}-{to}"));
                if !d1.is_dir() {
                    return Ok(None);
                }
                (d1, None)
            };

            let gate = self.bergamot_gate.clone();
            let text_owned = content.to_string();
            let (tx, rx) = tokio::sync::oneshot::channel();

            std::thread::Builder::new()
                .name("poolb-bergamot".to_string())
                .stack_size(BERGAMOT_STACK_SIZE)
                .spawn(move || {
                    let _guard = gate.lock();
                    let res = lib.translate_with_models(&dir1, dir2.as_deref(), &text_owned, is_html);
                    let _ = tx.send(res);
                })
                .map_err(|e| PoolbError::Internal(format!("failed to spawn Bergamot thread: {e}")))?;

            match rx.await {
                Ok(Ok(translated)) => Ok(Some(translated)),
                Ok(Err(err)) => {
                    tracing::warn!("offline Bergamot translation failed, will consider fallback: {err}");
                    Ok(None)
                }
                Err(_) => Ok(None),
            }
        }

        #[cfg(not(windows))]
        {
            let _ = (from, to, content, is_html, &self.bergamot_gate, BERGAMOT_STACK_SIZE);
            Ok(None)
        }
    }
}

fn default_translation_models_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("PoolbMail")
        .join("Translation Models")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_auto_detection_handles_scripts_and_latin_languages() {
        assert_eq!(
            detect_language("Hello Alice, please let me know if tomorrow works for the meeting.").code,
            "en"
        );
        assert_eq!(
            detect_language("Hola Carlos, muchas gracias por enviar los documentos para la reunión.").code,
            "es"
        );
        assert_eq!(
            detect_language("Bonjour Marie, merci pour votre message concernant les détails pour demain.").code,
            "fr"
        );
        assert_eq!(
            detect_language("Hallo Lukas, danke für die schnelle Antwort und die Unterlagen für morgen.").code,
            "de"
        );
        assert_eq!(detect_language("こんにちは、明日の会議についてご連絡しました。").code, "ja");
        assert_eq!(detect_language("안녕하세요, 내일 회의 일정 확인 부탁드립니다.").code, "ko");
        assert_eq!(detect_language("你好，请查看明天的会议安排和项目进度。").code, "zh-Hans");
        assert_eq!(detect_language("請問明天的會議與這個檔案應該怎麼處理？謝謝！").code, "zh-Hant");
        assert_eq!(detect_language("Привет, проверь пожалуйста документы к завтрашней встрече.").code, "ru");
        assert_eq!(detect_language("שלום, האם נוכל לתאם פגישה למחר?").code, "he");
        assert_eq!(detect_language("Γεια σας, ευχαριστώ για το μήνυμα.").code, "el");
    }

    #[test]
    fn language_code_normalization_and_cjk_spacing() {
        assert_eq!(normalize_language_code("iw"), "he");
        assert_eq!(normalize_language_code("no"), "nb");
        assert_eq!(normalize_language_code("zh-TW"), "zh-Hant");
        assert_eq!(normalize_language_code("zh-CN"), "zh-Hans");
        assert_eq!(
            fix_cjk_spacing("ja", "Hello world.How are you?Great!"),
            "Hello world. How are you? Great!"
        );
    }
}
