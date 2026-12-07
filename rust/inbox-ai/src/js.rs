//! Equivalentes de JavaScript usados nos prompts: fatiar por unidades UTF-16, `\s`, `trim` e datas de Brasília.

/// `\s` do JavaScript: espaços do Unicode e BOM, sem o NEL (U+0085).
pub fn is_js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// `String.prototype.trim`.
pub fn trim(s: &str) -> &str {
    s.trim_matches(is_js_space)
}

/// `s.replace(/\s+/g, " ")`.
pub fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_space = false;
    for c in s.chars() {
        if is_js_space(c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

/// `s.slice(0, n)`: n unidades UTF-16. Meio de um par substituto (emoji) é descartado, pois uma metade solta não existe em UTF-8.
pub fn slice(s: &str, n: usize) -> String {
    let mut units = 0usize;
    let mut out = String::new();
    for c in s.chars() {
        let w = c.len_utf16();
        if units + w > n {
            break;
        }
        units += w;
        out.push(c);
    }
    out
}

/// `s.slice(0, n)` já aparado: atalho de `trim` + `slice`.
pub fn trim_slice(s: &str, n: usize) -> String {
    slice(trim(s), n)
}

/// Brasília não tem horário de verão desde 2019: fixo em UTC-3.
const SP_OFFSET_MS: i64 = -3 * 3_600_000;

pub struct Civil {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    /// 0 = domingo.
    pub weekday: i64,
}

/// Data e hora de Brasília de um instante (ms desde 1970).
pub fn civil_sp(ms: i64) -> Civil {
    let local = ms + SP_OFFSET_MS;
    let days = local.div_euclid(86_400_000);
    let rest = local.rem_euclid(86_400_000);
    // Algoritmo de Howard Hinnant (dias desde 1970 -> data civil).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    Civil { year, month, day, hour: rest / 3_600_000, minute: rest % 3_600_000 / 60_000, weekday: (days + 4).rem_euclid(7) }
}

const WEEKDAYS: [&str; 7] = ["dom.", "seg.", "ter.", "qua.", "qui.", "sex.", "sáb."];

/// `toLocaleString("pt-BR", { day, month, hour, minute })`: "07/12, 14:05".
pub fn day_month_time(ms: i64) -> String {
    let c = civil_sp(ms);
    format!("{:02}/{:02}, {:02}:{:02}", c.day, c.month, c.hour, c.minute)
}

/// `localTime` do Jev: "seg. 07/12/2026 14:05" (dia da semana abreviado, sem vírgulas).
pub fn weekday_date_time(ms: i64) -> String {
    let c = civil_sp(ms);
    format!("{} {:02}/{:02}/{:04} {:02}:{:02}", WEEKDAYS[c.weekday as usize], c.day, c.month, c.year, c.hour, c.minute)
}

/// `stamp` do agente: "07/12/2026 14:05".
pub fn date_time(ms: i64) -> String {
    let c = civil_sp(ms);
    format!("{:02}/{:02}/{:04} {:02}:{:02}", c.day, c.month, c.year, c.hour, c.minute)
}

/// `toLocaleTimeString("pt-BR", { hour, minute })`: "14:05".
pub fn hora(ms: i64) -> String {
    let c = civil_sp(ms);
    format!("{:02}:{:02}", c.hour, c.minute)
}

/// Instante atual (ms).
pub fn now_ms() -> i64 {
    inbox_core::js::now_ms()
}

/// Número como o `JSON.stringify` do JS o escreve (2 e não 2.0).
pub fn num(n: f64) -> serde_json::Value {
    if n.fract() == 0.0 && n.abs() < 1e15 { serde_json::json!(n as i64) } else { serde_json::json!(n) }
}

/// Troca números inteiros escritos como float (1.0) pelo inteiro, como o `JSON.stringify` do JS os imprime.
pub fn normalize_numbers(v: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match v {
        Value::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() => num(f),
            _ => Value::Number(n),
        },
        Value::Array(a) => Value::Array(a.into_iter().map(normalize_numbers).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, normalize_numbers(v))).collect()),
        other => other,
    }
}

/// `Math.round`: arredonda meios para cima (inclusive os negativos, -2.5 vira -2).
pub fn round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// Número como o JS o converte em texto (`${n}`): inteiro sem `.0`.
pub fn fmt_num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e21 { format!("{}", n as i64) } else { format!("{n}") }
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `new Date(ms).toISOString()`: "2026-12-07T14:05:00.000Z" (UTC).
pub fn iso(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let rest = ms.rem_euclid(86_400_000);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z", rest / 3_600_000, rest % 3_600_000 / 60_000, rest % 60_000 / 1000, rest % 1000)
}

/// `new Date(texto).getTime()` para ISO 8601 ("2026-12-07T14:05:00Z", com frações e deslocamento); sem fuso vale UTC.
pub fn parse_iso(s: &str) -> Option<i64> {
    let s = s.trim();
    let (date, time) = match s.split_once(['T', ' ']) {
        Some((d, t)) => (d, Some(t)),
        None => (s, None),
    };
    let mut dp = date.split('-');
    let y: i64 = dp.next()?.parse().ok()?;
    let m: i64 = dp.next().map_or(Some(1), |v| v.parse().ok())?;
    let d: i64 = dp.next().map_or(Some(1), |v| v.parse().ok())?;
    if dp.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let mut ms = days_from_civil(y, m, d) * 86_400_000;
    if let Some(t) = time {
        let (clock, offset) = if let Some(c) = t.strip_suffix(['Z', 'z']) {
            (c, 0)
        } else if let Some(i) = t.rfind(['+', '-']).filter(|&i| i > 0) {
            let (c, o) = t.split_at(i);
            let sign = if o.starts_with('-') { -1 } else { 1 };
            let digits: String = o[1..].chars().filter(char::is_ascii_digit).collect();
            let (hh, mm) = (digits.get(0..2)?.parse::<i64>().ok()?, digits.get(2..4).map_or(Some(0), |v| v.parse::<i64>().ok())?);
            (c, sign * (hh * 60 + mm) * 60_000)
        } else {
            (t, 0)
        };
        let mut cp = clock.split(':');
        let h: i64 = cp.next()?.parse().ok()?;
        let mi: i64 = cp.next().map_or(Some(0), |v| v.parse().ok())?;
        let sec = cp.next().unwrap_or("0");
        let (whole, frac) = sec.split_once('.').unwrap_or((sec, ""));
        let se: i64 = whole.parse().ok()?;
        let fr: i64 = if frac.is_empty() { 0 } else { format!("{:0<3}", &frac[..frac.len().min(3)]).parse().ok()? };
        ms += h * 3_600_000 + mi * 60_000 + se * 1000 + fr - offset;
    }
    Some(ms)
}

/// `encodeURIComponent`.
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
