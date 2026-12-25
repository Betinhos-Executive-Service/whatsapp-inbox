//! Servidor MCP do Claude Code: registro (`claude mcp add/remove/get`), arquivo de descoberta
//! (`mcp.json`) e o estado da rota `/api/mcp/status`. Porte de `server/mcp-register.ts` e `server/mcp-file.ts`.
//! O servidor em si (stdio) fica em `mcp_server.rs`.

use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use inbox_ai::claude::{ClaudeRun, ProcessRunner, find_claude_bin};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MCP_NAME: &str = "whatsapp-inbox";
/// Argumento que faz o executável virar o servidor MCP (stdio), sem janela nem servidor HTTP.
pub const MCP_ARG: &str = "mcp";
const TIMEOUT_MS: u64 = 30_000;

/// Como o Claude Code abre o processo MCP: o próprio executável com o subcomando `mcp`.
#[derive(Clone, Debug, PartialEq)]
pub struct McpEntry {
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

impl McpEntry {
    /// O executável atual em modo MCP, apontando para o `mcp.json` dado. No AppImage o executável
    /// atual fica em `/tmp/.mount_*`, que some ao fechar: vale o próprio AppImage (`APPIMAGE`).
    pub fn for_current_exe(file: &Path) -> Option<Self> {
        let exe = exe_path(std::env::var_os("APPIMAGE"), std::env::current_exe().ok())?;
        Some(Self { command: exe.to_string_lossy().into_owned(), args: vec![MCP_ARG.into()], env: vec![("INBOX_MCP_FILE".into(), file.to_string_lossy().into_owned())] })
    }
}

/// Caminho que o Claude Code deve abrir: `APPIMAGE` (não vazio) vence o executável atual. Função pura, sem ler o ambiente.
pub fn exe_path(appimage: Option<std::ffi::OsString>, current: Option<PathBuf>) -> Option<PathBuf> {
    appimage.filter(|v| !v.is_empty()).map(PathBuf::from).or(current)
}

/// Há registro do servidor, mas apontando para outro comando (Electron apagado, AppImage movido): deve ser refeito.
/// Sem registro nenhum, a pessoa nunca registrou: não registra sozinho.
/// Compara comando E argumentos: o AppImage do Electron registrava `<exe> --mcp-server`; se o novo ficar no
/// mesmo caminho, só o comando não distingue e o Claude Code abriria o app com janela.
pub fn is_stale(output: &str, ok: bool, command: &str, args: &[String]) -> bool {
    is_registered(output, ok, None) && !(is_registered(output, ok, Some(command)) && args_match(output, args))
}

/// Linha `Args:` do `claude mcp get` (argumentos separados por espaço); ausente vale "sem argumentos".
fn args_match(output: &str, args: &[String]) -> bool {
    let found = output.lines().find_map(|l| l.trim().strip_prefix("Args:")).map(str::trim).unwrap_or("");
    found == args.join(" ")
}

/// Ao abrir o app: refaz o registro se estiver desatualizado. `true` quando refez.
pub async fn refresh_if_stale(entry: Option<&McpEntry>, cwd: &Path) -> bool {
    let (Some(entry), Some(bin)) = (entry, find_claude_bin()) else { return false };
    let Ok(out) = ProcessRunner.run(&bin, &get_args(), "", cwd, TIMEOUT_MS).await else { return false };
    is_stale(&out, true, &entry.command, &entry.args) && register(Some(entry), cwd).await.is_ok()
}

/// Nome antes de `-e`: a opção é variádica e engoliria o nome; `--` encerra as opções.
pub fn add_args(entry: &McpEntry) -> Vec<String> {
    let mut args: Vec<String> = ["mcp", "add", "--scope", "user", MCP_NAME].map(String::from).into();
    for (k, v) in &entry.env {
        args.push("-e".into());
        args.push(format!("{k}={v}"));
    }
    args.push("--".into());
    args.push(entry.command.clone());
    args.extend(entry.args.iter().cloned());
    args
}

pub fn remove_args() -> Vec<String> {
    ["mcp", "remove", "--scope", "user", MCP_NAME].map(String::from).into()
}

pub fn get_args() -> Vec<String> {
    ["mcp", "get", MCP_NAME].map(String::from).into()
}

/// `claude mcp get` sai com erro (ou diz que não achou) quando o servidor não está registrado.
/// Com `command`, só vale o registro que aponta para este executável: um registro antigo (Node,
/// Electron, worktree apagado, AppImage em outro lugar) conta como não registrado e é refeito.
pub fn is_registered(output: &str, ok: bool, command: Option<&str>) -> bool {
    let lower = output.to_lowercase();
    ok && !["not found", "não encontrado", "no mcp server"].iter().any(|m| lower.contains(m)) && command.is_none_or(|c| output.contains(c))
}

fn quote(s: &str) -> String {
    if s.chars().any(|c| c.is_whitespace() || c == '"') { format!("\"{}\"", s.replace('"', "\\\"")) } else { s.to_string() }
}

/// Comando copiável para registrar à mão (o mesmo que o botão faz).
pub fn display_command(entry: &McpEntry, claude: &str) -> String {
    std::iter::once(quote(claude)).chain(add_args(entry).iter().map(|a| quote(a))).collect::<Vec<_>>().join(" ")
}

/// O `claude` colore o erro no terminal; na tela só o texto.
fn plain(e: anyhow::Error) -> anyhow::Error {
    let msg = e.to_string();
    let mut out = String::with_capacity(msg.len());
    let mut chars = msg.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            for n in chars.by_ref() {
                if n == 'm' {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    anyhow!(out)
}

/// `mcpRegistered`: `claude mcp get` sai com erro quando o servidor não existe, e isso vale "não registrado".
pub async fn registered(bin: &Path, entry: Option<&McpEntry>, cwd: &Path) -> bool {
    match ProcessRunner.run(bin, &get_args(), "", cwd, TIMEOUT_MS).await {
        Ok(out) => is_registered(&out, true, entry.map(|e| e.command.as_str())) && entry.is_none_or(|e| args_match(&out, &e.args)),
        Err(_) => false,
    }
}

/// `registerMcp`: remove antes (ignora se não existia) e registra de novo.
pub async fn register(entry: Option<&McpEntry>, cwd: &Path) -> Result<()> {
    let Some(bin) = find_claude_bin() else { return Err(anyhow!("Claude Code não encontrado neste PC. Instale e faça login com `claude` no terminal.")) };
    let Some(entry) = entry else { return Err(anyhow!("Registro indisponível neste modo de execução.")) };
    let _ = ProcessRunner.run(&bin, &remove_args(), "", cwd, TIMEOUT_MS).await;
    ProcessRunner.run(&bin, &add_args(entry), "", cwd, TIMEOUT_MS).await.map(|_| ()).map_err(plain)
}

pub async fn unregister(cwd: &Path) -> Result<()> {
    let Some(bin) = find_claude_bin() else { return Err(anyhow!("Claude Code não encontrado neste PC.")) };
    ProcessRunner.run(&bin, &remove_args(), "", cwd, TIMEOUT_MS).await.map(|_| ()).map_err(plain)
}

/// Corpo de GET `/api/mcp/status`.
pub async fn status(entry: Option<&McpEntry>, file: &Path, cwd: &Path) -> Value {
    let bin = find_claude_bin();
    let is_reg = match &bin {
        Some(b) => registered(b, entry, cwd).await,
        None => false,
    };
    let command = entry.map(|e| display_command(e, &bin.as_ref().map_or_else(|| "claude".to_string(), |b| b.to_string_lossy().into_owned())));
    json!({ "claudeFound": bin.is_some(), "registered": is_reg, "command": command, "file": file.to_string_lossy() })
}

// ---- arquivo de descoberta

/// Porta e token desta execução, lidos pelo processo MCP (outro processo, stdio).
/// Os campos soltos são os da conta principal: é só o que um processo MCP de versão anterior lê.
#[derive(Clone, Debug, PartialEq)]
pub struct McpInfo {
    pub port: u16,
    pub token: String,
    pub account: String,
    pub pid: u32,
    /// Todas as contas do app; a primeira é a principal. `read_file` nunca devolve vazio.
    pub accounts: Vec<McpAccount>,
}

/// Uma conta do app e onde o servidor dela está. Porta 0: a conta existe, mas o servidor dela não subiu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McpAccount {
    pub id: String,
    pub name: String,
    /// A conta aberta na janela do app.
    pub active: bool,
    pub port: u16,
    pub token: String,
}

impl McpInfo {
    /// `None` quando nenhuma conta subiu: não há com quem falar.
    pub fn for_accounts(accounts: Vec<McpAccount>) -> Option<Self> {
        let first = accounts.first().filter(|_| accounts.iter().any(|a| a.port != 0))?;
        Some(Self { port: first.port, token: first.token.clone(), account: first.id.clone(), pid: std::process::id(), accounts })
    }
}

/// `INBOX_MCP_FILE` ou a pasta de dados do app (`APPDATA`/home + "WhatsApp Inbox").
pub fn default_file() -> PathBuf {
    if let Some(f) = std::env::var_os("INBOX_MCP_FILE").filter(|v| !v.is_empty()) {
        return PathBuf::from(f);
    }
    let base = std::env::var_os("APPDATA").filter(|v| !v.is_empty()).or_else(|| std::env::var_os("HOME")).or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default();
    base.join("WhatsApp Inbox").join("mcp.json")
}

pub fn write_file(file: &Path, info: &McpInfo) -> std::io::Result<()> {
    let body = json!({ "port": info.port, "token": info.token, "account": info.account, "pid": info.pid, "accounts": info.accounts }).to_string();
    write_private(file, body.as_bytes())
}

/// Grava ao lado e troca: ninguém lê o arquivo pela metade.
pub(crate) fn write_private(file: &Path, body: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    // Guarda segredo (token da execução, verificador da senha): no Unix, só o dono lê.
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut out = opts.open(&tmp)?;
    std::io::Write::write_all(&mut out, body)?;
    // Queda de energia logo depois da troca não pode deixar o arquivo vazio: o do bloqueio abriria sem senha que sirva.
    out.sync_all()?;
    drop(out);
    std::fs::rename(&tmp, file).inspect_err(|_| remove_file(&tmp))
}

pub fn remove_file(file: &Path) {
    let _ = std::fs::remove_file(file);
}

/// `None` quando o arquivo não existe ou está inválido (app fechado ou versão antiga).
pub fn read_file(file: &Path) -> Option<McpInfo> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()?;
    let port = v.get("port")?.as_u64().filter(|p| *p <= 65535)? as u16;
    let token = v.get("token")?.as_str()?.to_string();
    let account = v.get("account")?.as_str()?.to_string();
    let pid = v.get("pid")?.as_u64().filter(|p| *p > 0)? as u32;
    let mut accounts: Vec<McpAccount> = v.get("accounts").and_then(|a| serde_json::from_value(a.clone()).ok()).unwrap_or_default();
    if accounts.is_empty() {
        // App anterior às várias contas no MCP, ou o servidor de desenvolvimento: só a principal.
        accounts.push(McpAccount { id: account.clone(), name: "Principal".into(), active: true, port, token: token.clone() });
    }
    accounts.iter().all(|a| a.port == 0 || valid_token(&a.token)).then_some(McpInfo { port, token, account, pid, accounts })
}

fn valid_token(t: &str) -> bool {
    t.len() == 64 && t.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> McpEntry {
        McpEntry { command: "C:\\Program Files\\Inbox\\inbox.exe".into(), args: vec!["mcp".into()], env: vec![("INBOX_MCP_FILE".into(), "C:\\a b\\mcp.json".into())] }
    }

    #[test]
    fn argumentos_do_claude() {
        let a = add_args(&entry());
        assert_eq!(&a[..6], ["mcp", "add", "--scope", "user", "whatsapp-inbox", "-e"]);
        assert_eq!(&a[7..], ["--", "C:\\Program Files\\Inbox\\inbox.exe", "mcp"]);
        assert_eq!(get_args(), ["mcp", "get", "whatsapp-inbox"]);
        assert_eq!(remove_args(), ["mcp", "remove", "--scope", "user", "whatsapp-inbox"]);
    }

    #[test]
    fn registrado_e_comando() {
        assert!(is_registered("whatsapp-inbox:\n Type: stdio", true, None));
        assert!(!is_registered("No MCP server found", true, None));
        assert!(!is_registered("x", false, None));
        // Registro que aponta para outro executável (ex.: o Node de um worktree apagado) não vale.
        let atual = "whatsapp-inbox:\n  Type: stdio\n  Command: /home/r/Applications/WhatsApp-Inbox.AppImage\n  Args: mcp";
        let antigo = "whatsapp-inbox:\n  Type: stdio\n  Command: /usr/bin/node\n  Args: /tmp/x/server/mcp-main.ts";
        assert!(is_registered(atual, true, Some("/home/r/Applications/WhatsApp-Inbox.AppImage")));
        assert!(!is_registered(antigo, true, Some("/home/r/Applications/WhatsApp-Inbox.AppImage")));
        let c = display_command(&entry(), "claude");
        assert!(c.starts_with("claude mcp add --scope user whatsapp-inbox -e \"INBOX_MCP_FILE=C:\\a b\\mcp.json\" -- \"C:\\Program Files"));
    }

    #[test]
    fn registro_desatualizado() {
        let atual = "/home/r/App.AppImage";
        let antigo = "whatsapp-inbox:\n  Command: C:\\Users\\r\\AppData\\Local\\Programs\\whatsapp-inbox\\WhatsApp Inbox.exe\n  Args: x";
        let mcp = vec![MCP_ARG.to_string()];
        assert!(is_stale(antigo, true, atual, &mcp));
        assert!(!is_stale(&format!("whatsapp-inbox:\n  Command: {atual}\n  Args: mcp"), true, atual, &mcp));
        // Mesmo caminho do AppImage, mas registrado pelo Electron com `--mcp-server`: desatualizado.
        assert!(is_stale(&format!("whatsapp-inbox:\n  Command: {atual}\n  Args: --mcp-server"), true, atual, &mcp));
        assert!(is_stale(&format!("whatsapp-inbox:\n  Command: {atual}"), true, atual, &mcp));
        // Nunca registrado (ou claude falhou): não refaz sozinho.
        assert!(!is_stale("No MCP server found", true, atual, &mcp));
        assert!(!is_stale("", false, atual, &mcp));
        assert!(!is_registered(antigo, true, Some(atual)));
    }

    #[test]
    fn caminho_com_e_sem_appimage() {
        let cur = Some(PathBuf::from("/tmp/.mount_x/app"));
        assert_eq!(exe_path(Some("/home/r/A.AppImage".into()), cur.clone()), Some(PathBuf::from("/home/r/A.AppImage")));
        assert_eq!(exe_path(None, cur.clone()), cur);
        assert_eq!(exe_path(Some("".into()), cur.clone()), cur);
        assert_eq!(exe_path(None, None), None);
    }

    #[test]
    fn arquivo_de_descoberta() {
        let dir = std::env::temp_dir().join(format!("inbox-mcp-test-{}", std::process::id()));
        let f = dir.join("mcp.json");
        assert!(read_file(&f).is_none());
        let info = McpInfo { port: 4000, token: "a".repeat(64), account: "x".into(), pid: 7, accounts: vec![McpAccount { id: "x".into(), name: "X".into(), active: true, port: 4000, token: "a".repeat(64) }] };
        write_file(&f, &info).unwrap();
        assert_eq!(read_file(&f), Some(info));
        std::fs::write(&f, r#"{"port":4000,"token":"curto","account":"x","pid":7}"#).unwrap();
        assert!(read_file(&f).is_none());
        remove_file(&f);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn arquivo_com_todas_as_contas() {
        let file = std::env::temp_dir().join(format!("inbox-mcp-contas-{}", std::process::id())).join("mcp.json");
        let account = |id: &str, port| McpAccount { id: id.into(), name: id.into(), active: false, port, token: "a".repeat(if port == 0 { 0 } else { 64 }) };
        assert_eq!(McpInfo::for_accounts(vec![account("principal", 0)]), None, "nenhuma conta no ar");
        // A principal fora do ar não esconde as outras.
        for ports in [(5001, 5002), (0, 5002)] {
            let info = McpInfo::for_accounts(vec![account("principal", ports.0), account("c2", ports.1)]).unwrap();
            assert_eq!((info.port, info.account.as_str()), (ports.0, "principal"));
            write_file(&file, &info).unwrap();
            assert_eq!(read_file(&file).unwrap(), info);
        }
        // Arquivo de versão anterior do app: só a principal.
        std::fs::write(&file, json!({ "port": 5001, "token": "a".repeat(64), "account": "principal", "pid": 1 }).to_string()).unwrap();
        assert_eq!(read_file(&file).unwrap().accounts.iter().map(|a| (a.id.as_str(), a.port)).collect::<Vec<_>>(), [("principal", 5001)]);
        std::fs::write(&file, json!({ "port": 5001, "token": "curto", "account": "principal", "pid": 1 }).to_string()).unwrap();
        assert_eq!(read_file(&file), None);
    }
}
