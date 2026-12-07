//! PDF do voucher de confirmação com o template da Tela Voucher (pasta `voucher/`, copiada para `dist/voucher`);
//! porta de `server/voucher.ts`. O template busca as OS pelo `Xrm` do Dynamics; aqui um `Xrm` falso entrega os
//! dados que o Claude leu do Dataverse, e o Edge/Chrome/Chromium em modo headless imprime em A4. Nada é gravado
//! no Dataverse. Tudo BLOQUEANTE: o chamador usa `spawn_blocking`.
//!
//! Diferenças em relação ao TS:
//! - `voucher_schema` valida o JSON com as mensagens do zod 4 (primeiro problema, na ordem dos campos); o
//!   campo de data aceita ISO 8601 (data, ou data e hora com `T` ou espaço; fuso `Z`, `±HH:MM` ou `±HHMM`;
//!   sem fuso vale -03:00). O `Date.parse` do V8 aceita ainda formatos livres como "Oct 9 2026", que aqui são
//!   recusados (a mensagem de erro já pede ISO 8601).
//! - Comprimentos contam code units UTF-16, como o `.length` do JS.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use regex::{NoExpand, Regex};
use serde_json::{Map, Value, json};
use url::Url;

use crate::export::encode_uri_component;

const DATE_ERROR: &str = "Data e hora inválidas (use ISO 8601 com fuso, ex.: 2026-10-09T08:30:00-03:00).";
const RENDER_TIMEOUT: Duration = Duration::from_secs(60);

/// Uma OS do voucher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Servico {
    pub os: String,
    pub data_hora_saida: String,
    pub trajeto: String,
}

/// Dados do voucher, como o Claude lê das OS no Dataverse. Cabeçalho = dados da primeira OS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Voucher {
    pub servicos: Vec<Servico>,
    pub passageiros: Vec<String>,
    pub empresa: String,
    pub solicitante: String,
    pub email: String,
    pub telefone: String,
    pub observacoes: String,
    pub categoria_veiculo: String,
}

// ---- validação (mensagens do zod 4) ----

/// `trim()` do JS.
fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
}

fn type_name(v: Option<&Value>) -> &'static str {
    match v {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

fn expected(kind: &str, v: Option<&Value>) -> String {
    format!("Invalid input: expected {kind}, received {}", type_name(v))
}

/// Texto com limites de tamanho. `trim` aplica o `.trim()` antes das verificações; `default` vale para campo ausente.
fn text(v: Option<&Value>, trim: bool, min: usize, max: usize, default: Option<&str>) -> Result<String, String> {
    let s = match (v, default) {
        (None, Some(d)) => return Ok(d.to_string()),
        (Some(Value::String(s)), _) => s.as_str(),
        _ => return Err(expected("string", v)),
    };
    let s = if trim { js_trim(s) } else { s };
    let len = s.encode_utf16().count();
    if len < min {
        return Err(format!("Too small: expected string to have >={min} characters"));
    }
    if len > max {
        return Err(format!("Too big: expected string to have <={max} characters"));
    }
    Ok(s.to_string())
}

/// Mensagem de tamanho de lista fora do limite.
fn len_error(v: Option<&Value>, min: usize, max: usize) -> String {
    let n = if let Some(Value::Array(a)) = v { a.len() } else { 0 };
    if n < min { format!("Too small: expected array to have >={min} items") } else { format!("Too big: expected array to have <={max} items") }
}

/// Valida o JSON do voucher; `Err` traz a mensagem do primeiro problema.
pub(crate) fn voucher_schema(input: &Value) -> Result<Voucher, String> {
    let Value::Object(obj) = input else { return Err(expected("object", Some(input))) };
    let field = |k: &str| obj.get(k);

    // servicos: itens primeiro, depois o tamanho da lista.
    let raw = match field("servicos") {
        Some(Value::Array(a)) => a,
        other => return Err(expected("array", other)),
    };
    let mut servicos = Vec::new();
    for item in raw {
        let Value::Object(o) = item else { return Err(expected("object", Some(item))) };
        let os = text(o.get("os"), true, 1, 40, None)?;
        let when = text(o.get("dataHoraSaida"), true, 0, usize::MAX, None)?;
        if parse_date_ms(&when).is_none() {
            return Err(DATE_ERROR.to_string());
        }
        let trajeto = text(o.get("trajeto"), false, 0, 500, Some(""))?;
        servicos.push(Servico { os, data_hora_saida: when, trajeto });
    }
    if raw.is_empty() || raw.len() > 20 {
        return Err(len_error(field("servicos"), 1, 20));
    }

    let mut passageiros = Vec::new();
    match field("passageiros") {
        None => {}
        Some(Value::Array(a)) => {
            for p in a {
                passageiros.push(text(Some(p), true, 1, 200, None)?);
            }
            if a.len() > 20 {
                return Err(len_error(field("passageiros"), 0, 20));
            }
        }
        other => return Err(expected("array", other)),
    }

    Ok(Voucher {
        servicos,
        passageiros,
        empresa: text(field("empresa"), false, 0, 200, Some(""))?,
        solicitante: text(field("solicitante"), false, 0, 200, Some(""))?,
        email: text(field("email"), false, 0, 200, Some(""))?,
        telefone: text(field("telefone"), false, 0, 500, Some(""))?,
        observacoes: text(field("observacoes"), false, 0, 2000, Some(""))?,
        categoria_veiculo: text(field("categoriaVeiculo"), false, 0, 200, Some(""))?,
    })
}

// ---- Date.parse (ISO 8601) ----

/// Dias desde 1970-01-01 para ano/mês/dia (dia fora do mês rola para o seguinte, como o `MakeDay` do JS).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Lê `n` dígitos exatos no início de `s`.
fn digits(s: &str, n: usize) -> Option<(i64, &str)> {
    let head = s.get(..n)?;
    if !head.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((head.parse().ok()?, &s[n..]))
}

/// `Date.parse` do JS para ISO 8601: ms desde a época, ou `None` (NaN). Sem fuso, data e hora valem -03:00;
/// só a data vale UTC (regra do ECMAScript).
fn parse_date_ms(s: &str) -> Option<i64> {
    let (year, mut rest) = match s.as_bytes().first()? {
        b'+' | b'-' => {
            let (y, r) = digits(&s[1..], 6)?;
            (if s.starts_with('-') { -y } else { y }, r)
        }
        _ => digits(s, 4)?,
    };
    let (mut month, mut day) = (1, 1);
    if let Some(r) = rest.strip_prefix('-') {
        let (m, r) = digits(r, 2)?;
        month = m;
        rest = r;
        if let Some(r) = rest.strip_prefix('-') {
            let (d, r) = digits(r, 2)?;
            day = d;
            rest = r;
        }
    }
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let date_ms = days_from_civil(year, month, day) * 86_400_000;
    if rest.is_empty() {
        return Some(date_ms);
    }
    let rest = rest.strip_prefix(['T', 't', ' '])?;
    let (hour, rest) = digits(rest, 2)?;
    let (minute, mut rest) = digits(rest.strip_prefix(':')?, 2)?;
    let (mut second, mut millis) = (0, 0);
    if let Some(r) = rest.strip_prefix(':') {
        let (sec, r) = digits(r, 2)?;
        second = sec;
        rest = r;
        if let Some(r) = rest.strip_prefix('.') {
            let n = r.bytes().take_while(u8::is_ascii_digit).count();
            if n == 0 {
                return None;
            }
            let frac = format!("{:0<3}", &r[..n.min(3)]);
            millis = frac.parse().ok()?;
            rest = &r[n..];
        }
    }
    if hour > 24 || minute > 59 || second > 59 || (hour == 24 && (minute, second, millis) != (0, 0, 0)) {
        return None;
    }
    let offset_min = match rest {
        "" => -180,
        "Z" | "z" => 0,
        _ => {
            let sign = match rest.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let (oh, r) = digits(&rest[1..], 2)?;
            let (om, r) = digits(r.strip_prefix(':').unwrap_or(r), 2)?;
            if !r.is_empty() || oh > 23 || om > 59 {
                return None;
            }
            sign * (oh * 60 + om)
        }
    };
    Some(date_ms + ((hour * 60 + minute) * 60 + second) * 1000 + millis - offset_min * 60_000)
}

// ---- template ----

/// Arquivos do template lidos de `<dist>/voucher`.
pub(crate) struct VoucherAssets {
    pub html: String,
    pub css: String,
    pub js: String,
    pub logo: Vec<u8>,
}

pub(crate) fn read_voucher_assets(dir: &Path) -> anyhow::Result<VoucherAssets> {
    let read = |name: &str| std::fs::read(dir.join(name)).with_context(|| format!("Não consegui ler {name} em {}.", dir.display()));
    let utf8 = |name: &str| -> anyhow::Result<String> { String::from_utf8(read(name)?).with_context(|| format!("{name} não é UTF-8.")) };
    Ok(VoucherAssets {
        html: utf8("cr40f_VoucherConfirmacao.html")?,
        css: utf8("cr40f_VoucherConfirmacao.css")?,
        js: utf8("cr40f_VoucherConfirmacao.js")?,
        logo: read("cr40f_VoucherConfirmacaoLogo.png")?,
    })
}

const FORMATTED: &str = "@OData.Community.Display.V1.FormattedValue";
/// Tela de edição, avisos e versão da tela não vão para o papel.
const PRINT_ONLY_SHEETS: &str = ".app-toolbar,.settings-panel,.version-label,#loadingState,#errorState{display:none!important}";

/// GUID fictício no formato que o template aceita (`/^[0-9a-f-]{36}$/`).
fn fake_id(i: usize) -> String {
    format!("00000000-0000-4000-8000-{:012}", i + 1)
}

/// JSON dentro de `<script>`: `</script>` no texto não pode fechar a tag.
fn script_json(v: &Value) -> String {
    v.to_string().replace('<', "\\u003c")
}

/// Substitui o trecho (a primeira vez, ou todas); se o template mudou e o trecho sumiu, falha em vez de gerar PDF errado.
fn replace_once(text: &str, pattern: &str, value: &str, all: bool) -> anyhow::Result<String> {
    let re = Regex::new(pattern)?;
    if !re.is_match(text) {
        bail!("Template do voucher mudou: não achei /{pattern}/.");
    }
    // NoExpand: `$` no CSS ou no JS não vira padrão de troca.
    Ok(if all { re.replace_all(text, NoExpand(value)) } else { re.replace(text, NoExpand(value)) }.into_owned())
}

/// HTML autocontido (CSS, JS e logo embutidos) e os ids que o template lê de `?ids=`.
pub(crate) fn voucher_html(assets: &VoucherAssets, voucher: &Voucher) -> anyhow::Result<(String, Vec<String>)> {
    // O template tira o cabeçalho e os passageiros da primeira OS: a mais antiga primeiro (ordenação estável).
    let mut services: Vec<&Servico> = voucher.servicos.iter().collect();
    services.sort_by_key(|s| parse_date_ms(&s.data_hora_saida));
    let ids: Vec<String> = (0..services.len()).map(fake_id).collect();
    let mut records = Map::new();
    for (s, id) in services.iter().zip(&ids) {
        let mut r = Map::new();
        r.insert("cr40f_reservadeveculosid".into(), json!(id));
        r.insert("cr40f_id".into(), json!(s.os));
        r.insert("cr40f_dataehorriodesada".into(), json!(s.data_hora_saida));
        r.insert("cr40f_trajeto".into(), json!(s.trajeto));
        r.insert("cr40f_obsdeoperao".into(), json!(voucher.observacoes));
        r.insert("cr40f_email".into(), json!(voucher.email));
        r.insert("cr40f_passageirosetelefonedecontato".into(), json!(voucher.telefone));
        r.insert(format!("cr40f_tipodeveiculo{FORMATTED}"), json!(voucher.categoria_veiculo));
        r.insert(format!("_cr40f_cliente_value{FORMATTED}"), json!(voucher.empresa));
        r.insert(format!("_cr40f_solicitante_value{FORMATTED}"), json!(voucher.solicitante));
        records.insert(id.clone(), Value::Object(r));
    }
    let links: Vec<Value> = voucher.passageiros.iter().map(|name| json!({ format!("_cr40f_bancodedados_value{FORMATTED}"): name })).collect();
    let stub = format!(
        "(function(){{var R={},L={};window.Xrm={{WebApi:{{retrieveRecord:function(t,id){{return Promise.resolve(R[id]);}},retrieveMultipleRecords:function(){{return Promise.resolve({{entities:L}});}}}},Utility:{{getGlobalContext:function(){{return{{userSettings:{{userId:\"whatsapp-inbox\"}}}};}}}}}};}})();",
        script_json(&Value::Object(records)),
        script_json(&Value::Array(links)),
    );
    let mut html = assets.html.clone();
    html = replace_once(&html, r#"<link rel="stylesheet" href="\./cr40f_VoucherConfirmacao\.css[^"]*">"#, &format!("<style>{}</style><style media=\"print\">{PRINT_ONLY_SHEETS}</style>", assets.css), false)?;
    // html2canvas e jsPDF só servem ao botão Baixar PDF da tela; aqui quem gera é o navegador.
    html = Regex::new(r#"<script src="https://cdnjs\.cloudflare\.com/[^"]*"></script>\s*"#)?.replace_all(&html, NoExpand("")).into_owned();
    html = replace_once(&html, r#"<script src="\./cr40f_VoucherConfirmacao\.js[^"]*"></script>"#, &format!("<script>{stub}</script><script>{}</script>", assets.js), false)?;
    html = replace_once(&html, r"\./cr40f_VoucherConfirmacaoLogo\.png", &format!("data:image/png;base64,{}", STANDARD.encode(&assets.logo)), true)?;
    Ok((html, ids))
}

/// Nome do anexo no WhatsApp: "Voucher OS-1896 + OS-1897.pdf".
pub(crate) fn voucher_file_name(voucher: &Voucher) -> String {
    // Cada sequência de caracteres proibidos no Windows vira um único "-".
    let forbidden = Regex::new(r#"[\\/:*?"<>|]+"#).expect("regex fixa");
    let os: Vec<String> = voucher.servicos.iter().map(|s| forbidden.replace_all(&s.os, "-").into_owned()).collect();
    format!("Voucher {}.pdf", os.join(" + "))
}

// ---- navegador ----

/// Linux: navegadores no PATH. Sem snap (/snap/bin e o chromium-browser do Ubuntu, que só chama o snap):
/// o snap tem /tmp próprio e não acharia o voucher.
const LINUX_BROWSERS: [&str; 5] = ["google-chrome-stable", "google-chrome", "microsoft-edge-stable", "microsoft-edge", "chromium"];

/// Edge (vem com o Windows) ou Chrome; no Linux, Chrome, Edge ou Chromium. `VOUCHER_BROWSER` força um caminho.
pub(crate) fn find_browser() -> Option<PathBuf> {
    find_browser_with(&|k| std::env::var(k).ok(), cfg!(windows))
}

fn find_browser_with(env: &dyn Fn(&str) -> Option<String>, windows: bool) -> Option<PathBuf> {
    if let Some(forced) = env("VOUCHER_BROWSER").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(forced);
        return p.exists().then_some(p);
    }
    if !windows {
        let path = env("PATH").unwrap_or_default();
        let dirs: Vec<PathBuf> = std::env::split_paths(&path).filter(|d| !d.as_os_str().is_empty() && !d.starts_with("/snap/")).collect();
        for name in LINUX_BROWSERS {
            for dir in &dirs {
                if dir.join(name).exists() {
                    return Some(dir.join(name));
                }
            }
        }
        return None;
    }
    let roots: Vec<String> = ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"].iter().filter_map(|k| env(k)).filter(|r| !r.is_empty()).collect();
    let apps = [Path::new("Microsoft").join("Edge").join("Application").join("msedge.exe"), Path::new("Google").join("Chrome").join("Application").join("chrome.exe")];
    for app in &apps {
        for root in &roots {
            let p = Path::new(root).join(app);
            if p.exists() {
                return Some(p);
            }
        }
    }
    None
}

/// Roda o navegador sem janela e espera até `RENDER_TIMEOUT`; o código de saída não importa (o que vale é o PDF).
fn run_browser(bin: &Path, args: &[String]) -> anyhow::Result<()> {
    let mut cmd = Command::new(bin);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|e| anyhow::anyhow!("Não foi possível abrir o navegador para gerar o PDF ({e})."))?;
    let start = Instant::now();
    loop {
        if child.try_wait()?.is_some() {
            return Ok(());
        }
        if start.elapsed() >= RENDER_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            bail!("O navegador demorou demais para gerar o PDF do voucher.");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Pasta temporária própria, apagada ao sair de escopo.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> anyhow::Result<Self> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("inbox-voucher-{}-{nanos}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Imprime o voucher em PDF num perfil temporário (não mexe no navegador aberto da pessoa).
/// `assets_dir` é `<dist>/voucher`. Devolve `(bytes do PDF, nome do arquivo)`.
pub(crate) fn render_voucher_pdf(assets_dir: &Path, voucher: &Voucher) -> anyhow::Result<(Vec<u8>, String)> {
    let Some(browser) = find_browser() else { bail!("Edge, Chrome ou Chromium não encontrado neste computador para gerar o PDF do voucher.") };
    let (html, ids) = voucher_html(&read_voucher_assets(assets_dir)?, voucher)?;
    let tmp = TempDir::new()?;
    let page = tmp.0.join("voucher.html");
    let out = tmp.0.join("voucher.pdf");
    std::fs::write(&page, html)?;
    let mut url = Url::from_file_path(&page).map_err(|()| anyhow::anyhow!("Caminho temporário inválido."))?.to_string();
    url.push_str(&format!("?ids={}", encode_uri_component(&serde_json::to_string(&ids)?)));
    let args = vec![
        "--headless=new".to_string(),
        "--disable-gpu".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-extensions".into(),
        format!("--user-data-dir={}", tmp.0.join("perfil").display()),
        "--no-pdf-header-footer".into(),
        // Dá tempo de carregar a fonte e o template montar a página (Promise + requestAnimationFrame).
        "--virtual-time-budget=15000".into(),
        format!("--print-to-pdf={}", out.display()),
        url,
    ];
    run_browser(&browser, &args)?;
    let body = std::fs::read(&out).ok().filter(|b| !b.is_empty());
    let Some(body) = body else { bail!("O navegador não gerou o PDF do voucher.") };
    Ok((body, voucher_file_name(voucher)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok() -> Value {
        json!({"servicos": [{"os": " OS-1897 ", "dataHoraSaida": "2026-10-10T08:30:00-03:00"}, {"os": "OS-1896", "dataHoraSaida": " 2026-10-09T08:30:00-03:00 ", "trajeto": "A <b> B"}]})
    }

    fn erro(v: Value) -> String {
        voucher_schema(&v).unwrap_err()
    }

    #[test]
    fn schema_aceita_e_aplica_padroes() {
        let v = voucher_schema(&ok()).unwrap();
        assert_eq!(v.servicos[0], Servico { os: "OS-1897".into(), data_hora_saida: "2026-10-10T08:30:00-03:00".into(), trajeto: String::new() });
        assert_eq!(v.servicos[1].data_hora_saida, "2026-10-09T08:30:00-03:00");
        assert!(v.passageiros.is_empty() && v.empresa.is_empty());
    }

    #[test]
    fn schema_mensagens_do_zod() {
        let s = |extra: Value| {
            let mut base = ok();
            base.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            base
        };
        assert_eq!(erro(json!({})), "Invalid input: expected array, received undefined");
        assert_eq!(erro(json!(null)), "Invalid input: expected object, received null");
        assert_eq!(erro(json!([])), "Invalid input: expected object, received array");
        assert_eq!(erro(json!({"servicos": "x"})), "Invalid input: expected array, received string");
        assert_eq!(erro(json!({"servicos": []})), "Too small: expected array to have >=1 items");
        assert_eq!(erro(json!({"servicos": [{}]})), "Invalid input: expected string, received undefined");
        assert_eq!(erro(json!({"servicos": [{"os": "", "dataHoraSaida": "x"}]})), "Too small: expected string to have >=1 characters");
        assert_eq!(erro(json!({"servicos": [{"os": "a", "dataHoraSaida": "x"}]})), DATE_ERROR);
        assert_eq!(erro(json!({"servicos": [{"os": "a".repeat(41), "dataHoraSaida": 5}]})), "Too big: expected string to have <=40 characters");
        assert_eq!(erro(json!({"servicos": [{"os": "a", "dataHoraSaida": "2026-10-09T08:30:00Z", "trajeto": 5}]})), "Invalid input: expected string, received number");
        assert_eq!(erro(json!({"servicos": vec![ok()["servicos"][0].clone(); 21]})), "Too big: expected array to have <=20 items");
        assert_eq!(erro(s(json!({"passageiros": [""]}))), "Too small: expected string to have >=1 characters");
        assert_eq!(erro(s(json!({"passageiros": "x"}))), "Invalid input: expected array, received string");
        assert_eq!(erro(s(json!({"passageiros": vec!["a"; 21]}))), "Too big: expected array to have <=20 items");
        assert_eq!(erro(s(json!({"empresa": "a".repeat(201)}))), "Too big: expected string to have <=200 characters");
        assert_eq!(erro(s(json!({"empresa": null}))), "Invalid input: expected string, received null");
        assert_eq!(erro(s(json!({"observacoes": "a".repeat(2001)}))), "Too big: expected string to have <=2000 characters");
        assert_eq!(erro(s(json!({"telefone": "a".repeat(501)}))), "Too big: expected string to have <=500 characters");
    }

    #[test]
    fn datas_iso() {
        assert_eq!(parse_date_ms("2026-10-09T08:30:00-03:00"), Some(1_791_545_400_000));
        assert_eq!(parse_date_ms("2026-10-09T08:30"), Some(1_791_545_400_000));
        assert_eq!(parse_date_ms("2026-10-09 08:30:00"), Some(1_791_545_400_000));
        assert_eq!(parse_date_ms("2026-10-09T08:30:00+0300"), Some(1_791_523_800_000));
        assert_eq!(parse_date_ms("2026-10-09T08:30:00.1234Z"), Some(1_791_534_600_123));
        assert_eq!(parse_date_ms("2026-10-09T24:00"), Some(1_791_601_200_000));
        assert_eq!(parse_date_ms("2026-02-30"), Some(1_772_409_600_000));
        assert_eq!(parse_date_ms("2026-10"), Some(1_790_812_800_000));
        assert_eq!(parse_date_ms("2026"), Some(1_767_225_600_000));
        for ruim in ["", "x", "2026-13-01", "2026-10-09T08:60:00Z", "2026-10-09T08Z", "2026-10-09T8:30:00Z", "2026-10-09T08:30:00-03", "2026-10-09T24:00:01", "2026-10-09T08:30:00.Z"] {
            assert_eq!(parse_date_ms(ruim), None, "{ruim}");
        }
    }

    #[test]
    fn nome_do_arquivo() {
        let v = voucher_schema(&json!({"servicos": [{"os": "OS-1896", "dataHoraSaida": "2026-10-09T08:30:00Z"}, {"os": "OS/1897:::x", "dataHoraSaida": "2026-10-09T08:30:00Z"}]})).unwrap();
        assert_eq!(voucher_file_name(&v), "Voucher OS-1896 + OS-1897-x.pdf");
    }

    #[test]
    fn html_com_xrm_falso() {
        let assets = VoucherAssets {
            html: "<head><link rel=\"stylesheet\" href=\"./cr40f_VoucherConfirmacao.css?v=3\"><script src=\"https://cdnjs.cloudflare.com/x.js\"></script>\n</head><img src=\"./cr40f_VoucherConfirmacaoLogo.png\"><script src=\"./cr40f_VoucherConfirmacao.js?v=3\"></script>".into(),
            css: "a{b:$1}".into(),
            js: "var x='$&';".into(),
            logo: vec![1, 2, 3],
        };
        let mut data = voucher_schema(&ok()).unwrap();
        data.observacoes = "</script>".into();
        data.passageiros = vec!["Ana".into()];
        let (html, ids) = voucher_html(&assets, &data).unwrap();
        // A OS mais antiga (1896) vem primeiro: id 1.
        assert_eq!(ids, ["00000000-0000-4000-8000-000000000001", "00000000-0000-4000-8000-000000000002"]);
        assert!(html.contains("<style>a{b:$1}</style><style media=\"print\">.app-toolbar"));
        assert!(html.contains("var x='$&';"));
        assert!(!html.contains("cdnjs"));
        assert!(html.contains("src=\"data:image/png;base64,AQID\""));
        assert!(html.contains("\"cr40f_id\":\"OS-1896\""));
        assert!(html.contains("\\u003c/script>"));
        assert!(html.contains("\"_cr40f_bancodedados_value@OData.Community.Display.V1.FormattedValue\":\"Ana\""));
        assert!(html.contains("window.Xrm={WebApi:{retrieveRecord"));
        // Template sem os trechos esperados falha.
        let ruim = VoucherAssets { html: "<html></html>".into(), ..assets };
        assert!(voucher_html(&ruim, &data).unwrap_err().to_string().contains("Template do voucher mudou"));
    }

    #[test]
    fn busca_do_navegador() {
        let dir = std::env::temp_dir().join(format!("inbox-find-browser-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("chromium"), b"").unwrap();
        let path = format!("/snap/bin:{}", dir.display());
        let achou = find_browser_with(&|k| (k == "PATH").then(|| path.clone()), false);
        assert_eq!(achou, Some(dir.join("chromium")));
        let forcado = dir.join("chromium").display().to_string();
        assert_eq!(find_browser_with(&|k| (k == "VOUCHER_BROWSER").then(|| forcado.clone()), false), Some(dir.join("chromium")));
        assert_eq!(find_browser_with(&|k| (k == "VOUCHER_BROWSER").then(|| "/nao/existe".to_string()), false), None);
        assert_eq!(find_browser_with(&|_| None, false), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
