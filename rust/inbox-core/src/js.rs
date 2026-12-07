//! Comportamentos do JavaScript que o app antigo usava e a interface espera iguais:
//! `String(x)`, `localeCompare(..., "pt-BR")` e o recorte de termos da busca.

use std::cmp::Ordering;
use std::sync::LazyLock;

use icu_collator::options::{CollatorOptions, Strength};
use icu_collator::{Collator, CollatorBorrowed};
use icu_locale_core::locale;
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

/// `String(v)` do JavaScript para um valor vindo de JSON.parse.
pub fn js_string(v: Option<&Value>) -> String {
    match v {
        None => "undefined".into(),
        Some(Value::Null) => "null".into(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => js_number(n.as_f64().unwrap_or(0.0)),
        Some(Value::Array(a)) => a.iter().map(|x| if x.is_null() { String::new() } else { js_string(Some(x)) }).collect::<Vec<_>>().join(","),
        Some(Value::Object(_)) => "[object Object]".into(),
    }
}

pub fn js_number(f: f64) -> String {
    if f.is_nan() {
        "NaN".into()
    } else if f.fract() == 0.0 && f.abs() < 1e21 {
        format!("{}", f as i64)
    } else {
        let s = serde_json::Number::from_f64(f).map(|n| n.to_string()).unwrap_or_default();
        s
    }
}

static COLLATOR_DEFAULT: LazyLock<CollatorBorrowed<'static>> =
    LazyLock::new(|| Collator::try_new(locale!("pt-BR").into(), CollatorOptions::default()).expect("collator pt-BR"));

static COLLATOR_BASE: LazyLock<CollatorBorrowed<'static>> = LazyLock::new(|| {
    let mut o = CollatorOptions::default();
    o.strength = Some(Strength::Primary);
    Collator::try_new(locale!("pt-BR").into(), o).expect("collator pt-BR base")
});

/// `a.localeCompare(b, "pt-BR")`.
pub fn locale_cmp(a: &str, b: &str) -> Ordering {
    COLLATOR_DEFAULT.compare(a, b)
}

/// `a.localeCompare(b, "pt-BR", { sensitivity: "base" })`.
pub fn locale_cmp_base(a: &str, b: &str) -> Ordering {
    COLLATOR_BASE.compare(a, b)
}

/// Termos da busca como prefixos do FTS (sem acento vem do índice). None sem termo.
/// Igual a `query.normalize("NFC").match(/[\p{L}\p{N}]+/gu)`, no máximo 8 termos.
pub fn fts_match(query: &str) -> Option<String> {
    let norm: String = query.nfc().collect();
    let mut terms: Vec<String> = Vec::new();
    let mut cur = String::new();
    for ch in norm.chars() {
        if ch.is_alphabetic() || ch.is_numeric() {
            cur.push(ch);
        } else if !cur.is_empty() {
            terms.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        terms.push(cur);
    }
    if terms.is_empty() {
        return None;
    }
    Some(terms.iter().take(8).map(|t| format!("\"{t}\"*")).collect::<Vec<_>>().join(" "))
}

/// "Cotacao" e "Cotação" são a mesma etiqueta.
pub fn same_label_name(a: &str, b: &str) -> bool {
    fn norm(s: &str) -> String {
        js_trim(&s.nfd().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).collect::<String>().to_lowercase()).to_string()
    }
    norm(a) == norm(b)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// `\s` do JavaScript: espaços do Unicode e BOM, sem o NEL (U+0085) que o Rust também considera espaço.
pub fn is_js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// `String.prototype.trim` do JavaScript.
pub fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_space)
}

/// Primeiros `n` code units UTF-16 (o `slice(0, n)` do JS), sem partir um caractere ao meio.
pub fn slice_utf16(s: &str, n: usize) -> &str {
    let mut units = 0;
    for (i, c) in s.char_indices() {
        units += c.len_utf16();
        if units > n {
            return &s[..i];
        }
    }
    s
}

/// `slice(0, n)` que, como o JS, deixa a metade de um par substituto cortado (vira U+FFFD).
pub fn slice_utf16_lossy(s: &str, n: usize) -> String {
    let units: Vec<u16> = s.encode_utf16().take(n + 1).collect();
    if units.len() <= n {
        return s.to_string();
    }
    String::from_utf16_lossy(&units[..n])
}

/// `encodeURIComponent` do JS.
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
