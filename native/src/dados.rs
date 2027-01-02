//! Leitura do `inbox.db` do app atual, sempre em modo somente leitura.
use anyhow::Result;
use inbox_core::schema::{CHAT_BASE_SELECT, MESSAGE_COLUMNS, NOT_LOCKED};
use inbox_core::store::{decorate, person_name, query_rows, to_chat};
use rusqlite::{Connection, ErrorCode, OpenFlags, params};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub struct Conversa {
    pub jid: String,
    pub nome: String,
    pub resumo: String,
    pub em: i64,
    pub nao_lidas: i64,
    pub marcada_nao_lida: bool,
    pub fixada: bool,
    pub foto: Option<PathBuf>,
}

pub struct Mensagem {
    pub minha: bool,
    pub em: i64,
    pub texto: String,
    /// Mídia, apagada: texto que descreve, e não o que a pessoa escreveu.
    pub descreve: bool,
    pub autor: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum Falha {
    /// Outro Inbox (o app atual ou outro nativo) segura a pasta.
    JaAberto,
    Ausente,
    Ocupado,
    ComSenha,
    Outra(String),
}

impl From<rusqlite::Error> for Falha {
    fn from(e: rusqlite::Error) -> Self {
        match e.sqlite_error_code() {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => Falha::Ocupado,
            _ => Falha::Outra(e.to_string()),
        }
    }
}

impl From<anyhow::Error> for Falha {
    fn from(e: anyhow::Error) -> Self {
        e.downcast::<rusqlite::Error>().map_or_else(|e| Falha::Outra(e.to_string()), Falha::from)
    }
}

/// Pasta da conta ativa: `accounts.json` do app ou, sem ele, a pasta `data` de sempre.
pub fn pasta_da_conta(usuario: &Path) -> PathBuf {
    let registro = std::fs::read_to_string(usuario.join("accounts.json")).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    registro
        .and_then(|r| {
            let contas = r["accounts"].as_array()?;
            let conta = contas.iter().find(|a| a["id"] == r["active"]).or(contas.first())?;
            Some(PathBuf::from(conta["dataDir"].as_str()?))
        })
        .unwrap_or_else(|| usuario.join("data"))
}

pub fn pasta_do_usuario() -> PathBuf {
    std::env::var_os("INBOX_USER_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("WhatsApp Inbox"))
}

fn abre(pasta: &Path) -> Result<Connection, Falha> {
    let arquivo = pasta.join("inbox.db");
    if !arquivo.exists() {
        return Err(Falha::Ausente);
    }
    let conn = Connection::open_with_flags(arquivo, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    conn.busy_timeout(Duration::from_millis(250))?;
    Ok(conn)
}

/// Conversas da lista: trancadas e arquivadas ficam fora; fixadas primeiro, como no app atual.
pub fn conversas(usuario: &Path, pasta: &Path) -> Result<Vec<Conversa>, Falha> {
    // O protótipo não tem a tela de senha; sem ela, não mostra dados de quem protegeu o app.
    if usuario.join("app-lock.json").exists() {
        return Err(Falha::ComSenha);
    }
    let conn = abre(pasta)?;
    let fotos: HashMap<String, String> = conn
        .prepare("select jid, file from photos where file is not null")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let dir_fotos = pasta.join("photos");
    let mut stmt = conn.prepare(&format!(
        "{CHAT_BASE_SELECT} where c.last_at > 0 and c.archived = 0 and c.jid not in (select jid from locked_jids)
         order by c.pinned_at is null, c.pinned_at desc, c.last_at desc"
    ))?;
    let linhas = stmt.query_map([], to_chat)?;
    let mut saida = Vec::new();
    for chat in linhas {
        let c = chat?;
        let texto = uma_linha(&c.last_text.unwrap_or_default().chars().take(200).collect::<String>());
        saida.push(Conversa {
            foto: fotos.get(&c.jid).map(|f| dir_fotos.join(f)),
            resumo: if c.last_from_me && !texto.is_empty() { format!("Você: {texto}") } else { texto },
            nome: uma_linha(&c.name),
            jid: c.jid,
            em: c.last_at,
            nao_lidas: c.unread,
            marcada_nao_lida: c.marked_unread,
            fixada: c.pinned_at.is_some(),
        });
    }
    Ok(saida)
}

pub const MENSAGENS: i64 = 200;

/// Últimas mensagens da conversa, da mais antiga para a mais nova.
pub fn mensagens(pasta: &Path, jid: &str) -> Result<Vec<Mensagem>, Falha> {
    let conn = abre(pasta)?;
    let linhas = query_rows(
        &conn,
        &format!("select {MESSAGE_COLUMNS} from messages where chat_jid = ? and {NOT_LOCKED} order by at desc, rowid desc limit ?"),
        params![jid, MENSAGENS],
    )?;
    let grupo = jid.ends_with("@g.us");
    let mut saida = Vec::new();
    for m in decorate(&conn, jid, linhas)?.into_iter().rev() {
        saida.push(Mensagem {
            minha: m.from_me,
            em: m.at,
            descreve: m.kind != "text",
            texto: if m.text.is_empty() { format!("[{}]", m.kind) } else { m.text },
            autor: m.sender.filter(|_| grupo && !m.from_me).map(|s| person_name(&conn, &s)).transpose()?,
        });
    }
    Ok(saida)
}

fn uma_linha(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Iniciais do avatar sem foto; mesma regra de `ui/format.ts`.
pub fn iniciais(nome: &str) -> String {
    let limpo: String = nome.chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect();
    let partes: Vec<&str> = limpo.split_whitespace().collect();
    let letra = |p: &&str| p.chars().next();
    match partes.as_slice() {
        [] => "#".into(),
        [p] => letra(p).into_iter().flat_map(char::to_uppercase).collect(),
        [p, .., u] => letra(p).into_iter().chain(letra(u)).flat_map(char::to_uppercase).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pasta(nome: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("inbox-nativo-{}-{nome}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn com_banco(nome: &str, sql: &str) -> PathBuf {
        let p = pasta(nome);
        let arquivo = p.join("inbox.db");
        drop(inbox_core::Store::open(arquivo.to_str().unwrap()).unwrap());
        Connection::open(arquivo).unwrap().execute_batch(sql).unwrap();
        p
    }

    #[test]
    fn banco_ausente() {
        let p = pasta("ausente");
        assert_eq!(conversas(&p, &p).err(), Some(Falha::Ausente));
        assert!(!p.join("inbox.db").exists(), "ler não pode criar o banco");
    }

    #[test]
    fn banco_vazio() {
        let p = com_banco("vazio", "");
        assert!(conversas(&p, &p).unwrap().is_empty());
    }

    #[test]
    fn banco_ocupado() {
        let p = com_banco("ocupado", "pragma journal_mode = delete;");
        let dono = Connection::open(p.join("inbox.db")).unwrap();
        dono.execute_batch("begin exclusive").unwrap();
        assert_eq!(conversas(&p, &p).err(), Some(Falha::Ocupado));
        dono.execute_batch("rollback").unwrap();
        assert!(conversas(&p, &p).is_ok());
    }

    #[test]
    fn app_com_senha_nao_mostra_conversas() {
        let p = com_banco("senha", "");
        std::fs::write(p.join("app-lock.json"), "{}").unwrap();
        assert_eq!(conversas(&p, &p).err(), Some(Falha::ComSenha));
    }

    #[test]
    fn ordem_trancadas_e_arquivadas() {
        let p = com_banco(
            "ordem",
            "insert into chats (jid, saved_name, last_at, last_text, last_from_me, archived, pinned_at) values
               ('1@s.whatsapp.net', 'Antiga', 10, 'oi', 0, 0, null),
               ('2@s.whatsapp.net', 'Nova', 30, 'linha um' || char(10) || 'linha dois', 1, 0, null),
               ('3@s.whatsapp.net', 'Fixada', 5, 'oi', 0, 0, 1),
               ('4@s.whatsapp.net', 'Arquivada', 40, 'oi', 0, 1, null),
               ('5@s.whatsapp.net', 'Trancada', 50, 'segredo', 0, 0, null);
             insert into messages (chat_jid, id, raw_jid, from_me, at, text, kind) values
               ('1@s.whatsapp.net', 'b', '1@s.whatsapp.net', 0, 2, 'segunda', 'text'),
               ('1@s.whatsapp.net', 'a', '1@s.whatsapp.net', 1, 1, 'primeira', 'text'),
               ('5@s.whatsapp.net', 'c', '5@s.whatsapp.net', 0, 1, 'segredo', 'text');
             insert into locked_chats (jid) values ('5@s.whatsapp.net');",
        );
        let lista = conversas(&p, &p).unwrap();
        assert_eq!(lista.iter().map(|c| c.nome.as_str()).collect::<Vec<_>>(), ["Fixada", "Nova", "Antiga"]);
        assert_eq!(lista[1].resumo, "Você: linha um linha dois");
        let textos = |jid| mensagens(&p, jid).unwrap().into_iter().map(|m| m.texto).collect::<Vec<_>>();
        assert_eq!(textos("1@s.whatsapp.net"), ["primeira", "segunda"]);
        assert!(textos("5@s.whatsapp.net").is_empty());
    }

    #[test]
    fn iniciais_do_avatar() {
        for (nome, esperado) in [("Ágata de Souza", "ÁS"), ("🚗 João", "J"), ("🎉", "#"), ("", "#")] {
            assert_eq!(iniciais(nome), esperado, "{nome}");
        }
    }

    #[test]
    fn conta_ativa() {
        let p = pasta("contas");
        assert_eq!(pasta_da_conta(&p), p.join("data"));
        std::fs::write(p.join("accounts.json"), r#"{"accounts":[{"id":"a","dataDir":"A"},{"id":"b","dataDir":"B"}],"active":"b"}"#).unwrap();
        assert_eq!(pasta_da_conta(&p), PathBuf::from("B"));
    }
}
