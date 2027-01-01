//! Perfil do caminho frio: `cargo run --release --example prof -- <inbox.db>`.
use std::time::Instant;
fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).expect("caminho do banco");
    let store = inbox_core::Store::open(&path)?;
    let jid = store.list_chats(1)?[0].jid.clone();
    let t = |name: &str, n: u32, f: &mut dyn FnMut()| {
        f();
        let s = Instant::now();
        for _ in 0..n { f(); }
        println!("{name:<14} {:.3} ms", s.elapsed().as_secs_f64() * 1000.0 / n as f64);
    };
    let conn = rusqlite::Connection::open(&path)?;
    t("sql base", 50, &mut || {
        let mut st = conn.prepare_cached(&format!("{} where c.last_at > 0 order by c.last_at desc limit 5000", inbox_core::schema::CHAT_BASE_SELECT)).unwrap();
        let mut rows = st.query([]).unwrap();
        while let Some(r) = rows.next().unwrap() { let _ = r.get_ref(0).unwrap(); }
    });
    for (n, q) in [
        ("ai", "select chat_jid, count(*), coalesce(sum(input_tokens + output_tokens), 0), coalesce(sum(cost_usd), 0) from ai_usage indexed by ai_usage_chat_totals where chat_jid is not null group by chat_jid"),
        ("pins", "select p.chat_jid, json_group_array(json_object('id', p.message_id, 'until', p.until, 'at', p.at, 'text', m.text, 'fromMe', m.from_me)) from pins p left join messages m on m.chat_jid = p.chat_jid and m.id = p.message_id where p.until > unixepoch() * 1000 group by p.chat_jid"),
        ("rem", "select chat_jid, min(due_at) from reminders where done_at is null group by chat_jid"),
    ] {
        t(n, 50, &mut || {
            let mut st = conn.prepare_cached(q).unwrap();
            let mut rows = st.query([]).unwrap();
            while let Some(r) = rows.next().unwrap() { let _ = r.get_ref(0).unwrap(); }
        });
    }
    let mut list = Vec::new();
    t("list_chats", 50, &mut || list = store.list_chats(5000).unwrap());
    t("serialize", 50, &mut || { serde_json::to_vec(&list).unwrap(); });
    let mut msgs = Vec::new();
    t("messages80", 200, &mut || msgs = store.list_messages(&jid, None, 80).unwrap());
    t("ser msgs", 200, &mut || { serde_json::to_vec(&msgs).unwrap(); });
    t("search", 100, &mut || { store.search("obrigado", 50).unwrap(); });
    t("contacts", 50, &mut || { store.list_contacts().unwrap(); });
    Ok(())
}
