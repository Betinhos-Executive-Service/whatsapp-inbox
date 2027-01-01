//! Mede o que o app pede ao banco para abrir, etapa por etapa.
//! `abertura gera <inbox.db>` cria um banco fictício do tamanho de um de uso real;
//! `abertura mede <inbox.db>` abre uma vez e imprime `etapa<TAB>ms<TAB>KB lidos do disco` (KB só no Linux).
//! Com o disco frio a conta muda muito: esvazie o cache do sistema antes de cada `mede` (scripts/ci/mede-banco.sh).
use inbox_core::Store;
use rusqlite::params;
use std::time::Instant;

const CHATS: i64 = 600;
const MESSAGES: i64 = 93_000;
const AI_CALLS: i64 = 20_000;

fn jid(c: i64) -> String {
    if c % 9 == 4 { format!("1203630000{c:05}@g.us") } else { format!("55110000{c:05}@s.whatsapp.net") }
}

fn text(i: i64) -> String {
    let words = ["serviço", "motorista", "cliente", "reserva", "amanhã", "aeroporto", "horário", "confirmado", "obrigado", "endereço"];
    (0..4 + i % 14).map(|k| words[((i * 7 + k * 5) % 10) as usize]).collect::<Vec<_>>().join(" ")
}

fn generate(path: &str) -> anyhow::Result<()> {
    let store = Store::open(path)?;
    let now = 1_798_000_000_000i64;
    store.tx(|db| {
        let mut chat = db.prepare("insert into chats (jid, saved_name, last_at, last_text, last_from_me, unread) values (?, ?, ?, ?, ?, ?)")?;
        for c in 0..CHATS {
            chat.execute(params![jid(c), format!("Conceição Fictícia {c}"), now - c * 60_000, text(c), c % 3 == 0, if c % 5 == 1 { c % 130 } else { 0 }])?;
            db.execute("insert into chat_labels (chat_jid, label) values (?, 'Reserva')", [jid(c)])?;
        }
        // Mensagens de conversas diferentes chegam intercaladas: as de uma conversa ficam espalhadas pelo arquivo.
        let mut message = db.prepare("insert into messages (chat_jid, id, raw_jid, from_me, at, text, kind, raw) values (?, ?, ?, ?, ?, ?, 'text', ?)")?;
        for i in 0..MESSAGES {
            let (c, turn) = (i % CHATS, i / CHATS);
            let raw = format!("{{\"ficticio\":\"{}\"}}", "x".repeat(300 + (i % 5) as usize * 150));
            message.execute(params![jid(c), format!("FICTICIA{i}"), jid(c), (turn + c) % 3 == 0, now - c * 60_000 - (MESSAGES / CHATS - turn) * 1_500_000, format!("{}{}", text(turn * 13 + c), if i % 50 == 7 { " Congonhas" } else { "" }), raw])?;
        }
        let mut ai = db.prepare("insert into ai_usage (at, provider, kind, chat_jid, model, input_tokens, output_tokens, cost_usd) values (?, 'jev', 'classificar', ?, 'ficticio', ?, 40, ?)")?;
        for i in 0..AI_CALLS {
            ai.execute(params![now - i * 90_000, jid(i * 7 % CHATS), 900 + i % 700, 0.0001 * (i % 17) as f64])?;
        }
        Ok(())
    })?;
    store.write().execute_batch("pragma wal_checkpoint(truncate)")?;
    Ok(())
}

/// KB que o processo fez o disco ler até agora.
fn disk_kb() -> u64 {
    let io = std::fs::read_to_string("/proc/self/io").unwrap_or_default();
    io.lines().find_map(|l| l.strip_prefix("read_bytes: ")).and_then(|n| n.parse::<u64>().ok()).unwrap_or(0) / 1024
}

fn step<T>(name: &str, f: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    let (kb, start) = (disk_kb(), Instant::now());
    let out = f()?;
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    println!("{name}\t{ms:.3}\t{}", disk_kb() - kb);
    Ok(out)
}

fn measure(path: &str) -> anyhow::Result<()> {
    let store = step("abrir o banco", || Store::open(path))?;
    step("lista de conversas", || store.list_chats_json(5000))?;
    step("total de não lidas", || store.unread_total())?;
    step("abrir conversa (80)", || store.list_messages(&jid(0), None, 80))?;
    step("abrir outra conversa", || store.list_messages(&jid(300), None, 80))?;
    step("buscar palavra em 2% das mensagens", || store.search("congonhas", 50))?;
    step("buscar palavra em 1/3 ou mais", || store.search("aeroporto", 50))?;
    step("lista após 1 mudança", || {
        let db = store.write();
        db.execute("update chats set unread = unread + 1 where jid = ?", [jid(1)])?;
        db.touch(&jid(1));
        drop(db);
        store.list_chats_json(5000)
    })?;
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[1..] {
        ["gera", path] => generate(path),
        ["mede", path] => measure(path),
        _ => anyhow::bail!("uso: abertura gera|mede <inbox.db>"),
    }
}
