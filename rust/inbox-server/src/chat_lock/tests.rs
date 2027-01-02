use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

use inbox_core::calls::CallDirection;
use inbox_core::inputs::{IncomingMessage, LabelInput, NamesIn};

use super::*;
use crate::lock::AppLock;
use crate::password::test_password;
use crate::{Config, Running, start};

const MIN: u64 = 60_000;
/// Conversa trancada nos testes; o texto dela não pode sair em resposta nem evento nenhum.
const HIDDEN: &str = "5511900000001@s.whatsapp.net";
const SHOWN: &str = "5511900000002@s.whatsapp.net";
const UNKNOWN: &str = "5511900000077@s.whatsapp.net";
const GROUP: &str = "120363000000000009@g.us";
const LID: &str = "777000111222";
const TEXT: &str = "assunto reservado";

struct Rig {
    dir: PathBuf,
    time: Arc<AtomicU64>,
}

impl Rig {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("inbox-trancadas-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self { dir, time: Arc::new(AtomicU64::new(1_000)) }
    }
    fn clock(&self) -> Clock {
        let time = self.time.clone();
        Arc::new(move || time.load(SeqCst))
    }
    fn open(&self) -> Arc<ChatLock> {
        ChatLock::open(self.dir.join(FILE), self.clock())
    }
    fn app_lock(&self) -> Arc<AppLock> {
        AppLock::open(self.dir.join(crate::lock::FILE), self.clock())
    }
    fn pass(&self, ms: u64) {
        self.time.fetch_add(ms, SeqCst);
    }
}

#[test]
fn codigo_se_define_uma_vez_e_a_espera_sobrevive_a_reabrir() {
    let r = Rig::new("codigo");
    let l = r.open();
    let (right, wrong) = (test_password(), test_password());
    let short: String = right.chars().take(5).collect();
    assert!(!l.defined());
    assert!(matches!(l.check(&right), Err(CodeError::Undefined)));
    assert!(matches!(l.define(&short), Err(CodeError::Short)));
    assert!(!l.defined());
    l.define(&right).unwrap();
    assert!(matches!(l.define(&wrong), Err(CodeError::Defined)));
    l.check(&right).unwrap();

    assert!(matches!(l.check(&wrong), Err(CodeError::Wrong(1000))));
    r.pass(999);
    assert!(matches!(l.check(&right), Err(CodeError::Wait(1))));
    r.pass(1);
    assert!(matches!(l.check(&wrong), Err(CodeError::Wrong(2000))));
    let l = r.open();
    assert!(matches!(l.check(&right), Err(CodeError::Wait(2000))), "reabrir o app zerou a espera");
    r.pass(2000);
    l.check(&right).unwrap();
    assert!(matches!(l.check(&wrong), Err(CodeError::Wrong(1000))), "o acerto zera a espera");

    let saved = std::fs::read_to_string(&l.file).unwrap();
    assert!(!saved.contains(&right), "o arquivo guarda só o verificador");
    std::fs::write(&l.file, "{").unwrap();
    assert!(l.defined());
    assert!(matches!(l.check(&right), Err(CodeError::Unreadable)));
    assert!(matches!(l.define(&right), Err(CodeError::Unreadable)), "arquivo estragado não deixa definir outro código");
    // A saída do README: sem o arquivo, define-se um código novo.
    std::fs::remove_file(&l.file).unwrap();
    l.define(&wrong).unwrap();
    l.check(&wrong).unwrap();
}

#[test]
fn tentativas_em_paralelo_contam_uma_a_uma() {
    let r = Rig::new("paralelo");
    let l = r.open();
    l.define(&test_password()).unwrap();
    let tries: Vec<_> = (0..6).map(|_| (l.clone(), test_password())).map(|(l, guess)| std::thread::spawn(move || l.check(&guess))).collect();
    let results: Vec<_> = tries.into_iter().map(|t| t.join().unwrap()).collect();
    assert_eq!(results.iter().filter(|r| matches!(r, Err(CodeError::Wrong(1000)))).count(), 1, "{results:?}");
    assert_eq!(results.iter().filter(|r| matches!(r, Err(CodeError::Wait(_)))).count(), 5, "{results:?}");
}

async fn server(dir: &Path, lock: &Arc<AppLock>, chat_lock: &Arc<ChatLock>) -> Running {
    let cfg = Config {
        port: 0,
        data_dir: dir.into(),
        dist_dir: dir.join("dist"),
        wa_disabled: true,
        mcp_entry: None,
        mcp_file: dir.join("mcp.json"),
        audio: None,
        camera: None,
        lock: Some(lock.clone()),
        chat_lock: Some(chat_lock.clone()),
    };
    let s = start(cfg).await.unwrap();
    s.state.store.save_labels(&[LabelInput { name: "Reserva".into(), description: "x".into(), wa_id: None }]).unwrap();
    for (jid, text) in [(HIDDEN, TEXT), (SHOWN, "assunto comum"), (GROUP, "assunto do grupo")] {
        s.state.store.add_message(&message(jid, "M1", text), true).unwrap();
        s.state.store.set_names(jid, &NamesIn { saved: Some(format!("Nome {}", &jid[..13])), push: None }).unwrap();
        s.state.store.set_starred(jid, "M1", true).unwrap();
        s.state.store.record_label_example(jid, "Reserva", None).unwrap();
    }
    s
}

fn message(jid: &str, id: &str, text: &str) -> IncomingMessage {
    IncomingMessage { chat_jid: jid.into(), raw_jid: jid.into(), id: id.into(), at: 1_000, text: text.into(), kind: "text".into(), ..Default::default() }
}

/// Pedido à API; com `mcp`, manda o token como o processo MCP faz.
async fn call(s: &Running, method: &'static str, path: &str, body: Value, mcp: bool) -> (u16, Vec<u8>) {
    let (url, token) = (format!("http://127.0.0.1:{}{path}", s.port), mcp.then(|| s.token.clone()));
    tokio::task::spawn_blocking(move || {
        let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().http_status_as_error(false).proxy(None).allow_non_standard_methods(true).build());
        let mut req = ureq::http::Request::builder().method(method).uri(&url).header("content-type", "application/json");
        if let Some(t) = &token {
            req = req.header("x-inbox-token", t);
        }
        let mut res = if method == "GET" { agent.run(req.body(()).unwrap()) } else { agent.run(req.body(body.to_string()).unwrap()) }.unwrap();
        (res.status().as_u16(), res.body_mut().read_to_vec().unwrap())
    })
    .await
    .unwrap()
}

async fn get(s: &Running, path: &str) -> (u16, Value) {
    let (status, body) = call(s, "GET", path, Value::Null, false).await;
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

async fn post(s: &Running, path: &str, body: Value) -> (u16, Value) {
    let (status, body) = call(s, "POST", path, body, false).await;
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

fn path_of(jid: &str) -> String {
    jid.replace('@', "%40")
}

fn has(body: &[u8], text: &str) -> bool {
    body.windows(text.len()).any(|w| w == text.as_bytes())
}

/// Tudo que recebe o jid no caminho.
fn routes_of(jid: &str) -> Vec<(&'static str, String, Value)> {
    let chat = format!("/api/chats/{}", path_of(jid));
    let mut all = vec![
        ("PATCH", chat.clone(), json!({ "pinned": true })),
        ("DELETE", chat.clone(), json!({})),
        ("PUT", format!("{chat}/pending-draft"), json!({ "text": "oi" })),
        ("DELETE", format!("{chat}/pending-draft"), json!({})),
    ];
    for action in ["messages", "search?q=assunto", "pending-draft", "pending-draft/media", "info?id=M1", "export", "participants", "reminders", "media", "persona"] {
        all.push(("GET", format!("{chat}/{action}"), Value::Null));
    }
    for action in [
        "history", "read", "send-media", "album", "send-contacts", "lock", "call", "send", "poll", "vote", "location", "sticker", "star", "pin", "ephemeral", "block", "leave",
        "participants", "group-info", "photo", "accept-invite", "delete", "edit", "forward", "watch", "typing", "react", "reminders", "draft", "voucher", "summary", "persona",
        "classify", "pending-draft/send",
    ] {
        all.push(("POST", format!("{chat}/{action}"), json!({ "locked": false, "text": "oi" })));
    }
    let x = path_of(jid);
    for path in [format!("media/{x}/M1"), format!("media/{x}/M1/a.jpg"), format!("transcribe/{x}/M1"), format!("translations/{x}"), format!("chat-language/{x}"), format!("profile/{x}"), format!("photo/{x}")] {
        all.push(("GET", format!("/api/{path}"), Value::Null));
    }
    all.push(("DELETE", format!("/api/contacts/{x}"), json!({})));
    for path in [format!("transcribe/{x}/M1"), format!("transcribe/{x}/M1/summary"), format!("translations/{x}/M1")] {
        all.push(("POST", format!("/api/{path}"), json!({})));
    }
    all
}

/// Nenhuma porta da API entrega a trancada: por jid, no corpo, nas listas, no backup e no log.
async fn assert_hidden(s: &Running, mcp: bool) {
    let app = &s.state;
    for (method, path, body) in routes_of(HIDDEN) {
        let (status, body) = call(s, method, &path, body, mcp).await;
        // A foto responde como a de quem não tem foto.
        let expected = match path.split('/').nth(2) {
            Some("photo") => (404, ""),
            _ => (404, r#"{"error":"Conversa não encontrada."}"#),
        };
        assert_eq!((status, String::from_utf8_lossy(&body).as_ref()), expected, "{method} {path} (mcp {mcp})");
    }
    // Sem dizer que a conversa existe: a mesma resposta do número sem WhatsApp. O MCP só abre por telefone.
    let (status, body) = call(s, "POST", "/api/open-chat", json!({ "jid": HIDDEN }), mcp).await;
    let expected = if mcp { (400, "Informe o telefone.") } else { (500, "Este número não tem WhatsApp. Confira o DDD e os dígitos.") };
    assert_eq!((status, serde_json::from_slice::<Value>(&body).unwrap()["error"].as_str().unwrap()), expected);
    let reminder = app.store.list_reminders(HIDDEN).unwrap()[0].id;
    let shown = format!("/api/chats/{}", path_of(SHOWN));
    let by_body = [
        ("POST", "/api/translate".to_string(), json!({ "jid": HIDDEN, "text": "oi" })),
        ("POST", format!("/api/reminders/{reminder}/done"), json!({})),
        ("DELETE", format!("/api/reminders/{reminder}"), json!({})),
        ("POST", format!("{shown}/forward"), json!({ "id": "M1", "to": HIDDEN })),
        ("POST", format!("{shown}/sticker"), json!({ "chatJid": HIDDEN, "id": "M1" })),
        ("POST", format!("{shown}/send"), json!({ "text": "oi", "quotedId": "M1", "quotedChat": HIDDEN })),
    ];
    for (method, path, body) in by_body {
        let (status, body) = call(s, method, &path, body, mcp).await;
        assert_eq!(status, 404, "{method} {path}: {}", String::from_utf8_lossy(&body));
    }
    assert_eq!(app.store.list_reminders(HIDDEN).unwrap().len(), 1);
    let number = HIDDEN.split('@').next().unwrap();
    for path in ["chats", "search?q=assunto", "starred", "stickers", "contacts", "ai/usage?days=all", "send-log", "state", "labels", "calls"] {
        let (status, body) = call(s, "GET", &format!("/api/{path}"), Value::Null, mcp).await;
        assert_eq!(status, 200, "{path}");
        assert!(!has(&body, number) && !has(&body, LID) && !has(&body, TEXT), "{path} (mcp {mcp}) entrega a trancada");
    }
    let (status, backup) = call(s, "GET", "/api/backup", Value::Null, mcp).await;
    assert!(status == 200 && has(&backup, "assunto comum"));
    for text in ["reservado", number, "Nome 5511900000001", LID] {
        assert!(!has(&backup, text), "backup entrega a trancada: {text}");
    }
}

#[tokio::test]
async fn api_nao_entrega_trancada_sem_a_pasta_e_o_mcp_nunca() {
    let r = Rig::new("api");
    let s = server(&r.dir.join("a"), &r.app_lock(), &r.open()).await;
    let app = s.state.clone();
    let chat = format!("/api/chats/{}", path_of(HIDDEN));
    app.store.add_reminder(HIDDEN, i64::MAX / 2, "ligar", None).unwrap();
    let entry = |jid: &str| inbox_core::wa::DeliveryEntry { kind: "texto".into(), jid: jid.into(), id: Some("X".into()), ok: true, ms: 1, error: None };
    app.delivery.record(&entry(HIDDEN), 0);
    app.delivery.record(&entry(SHOWN), 0);
    // Envio de antes de o app saber o número do LID.
    app.delivery.record(&entry(&format!("{LID}@lid")), 0);
    app.store.map_lid(&format!("{LID}@lid"), HIDDEN).unwrap();

    // Sem código não tranca, e nada muda.
    assert_eq!(get(&s, "/api/locked").await, (200, json!({ "defined": false, "inUse": false, "open": false, "retryAfterMs": null })));
    assert_eq!(post(&s, &format!("{chat}/lock"), json!({ "locked": true })).await.0, 409);
    assert_eq!(get(&s, "/api/chats").await.1.as_array().unwrap().len(), 3);

    let (right, wrong) = (test_password(), test_password());
    assert_eq!(post(&s, "/api/locked/code", json!({ "code": right })).await.1["defined"], true);
    assert_eq!(post(&s, &format!("{chat}/lock"), json!({ "locked": true })).await, (200, json!({ "locked": true })));
    assert_eq!(get(&s, "/api/chats").await.1.as_array().unwrap().len(), 2);
    assert_eq!(get(&s, "/api/locked/chats").await.0, 423);
    assert_hidden(&s, false).await;
    assert_hidden(&s, true).await;
    // Salvar contato e conferir número: o da trancada conta como sem WhatsApp.
    let ctx = Ctx { app: app.clone(), method: Default::default(), path: String::new(), query: Vec::new(), headers: Default::default(), body: Default::default() };
    let found = |jid: &str| crate::actions::visible(&app, ctx.quem(), Some(jid.into())).unwrap();
    assert!(found(HIDDEN).is_none() && found(SHOWN).is_some());

    // Código errado: erro, espera e pasta fechada; a resposta não repete o que foi digitado.
    let (status, body) = post(&s, "/api/locked/open", json!({ "code": wrong })).await;
    assert_eq!((status, body["retryAfterMs"].as_u64()), (401, Some(1000)));
    assert!(!body.to_string().contains(&wrong));
    assert_eq!(post(&s, "/api/locked/open", json!({ "code": right })).await.0, 429);
    assert_hidden(&s, false).await;
    r.pass(1000);
    let (status, body) = post(&s, "/api/locked/open", json!({ "code": right })).await;
    assert_eq!((status, &body["open"]), (200, &json!(true)));
    assert!(!body.to_string().contains(&right));

    // Aberta: a interface lê e organiza; as listas gerais continuam sem ela; o MCP continua sem ver.
    let list = get(&s, "/api/locked/chats").await.1;
    assert_eq!((list.as_array().unwrap().len(), &list[0]["jid"], &list[0]["locked"]), (1, &json!(HIDDEN), &json!(true)));
    assert_eq!(get(&s, &format!("{chat}/messages")).await.1[0]["text"], TEXT);
    assert_eq!(post(&s, &format!("{chat}/read"), json!({})).await.1["unread"], 0);
    assert!(has(&call(&s, "GET", &format!("{chat}/export"), Value::Null, false).await.1, TEXT));
    assert!(has(&call(&s, "GET", "/api/backup", Value::Null, false).await.1, TEXT), "com a pasta aberta o backup é completo");
    assert_eq!(get(&s, "/api/chats").await.1.as_array().unwrap().len(), 2);
    assert_eq!(get(&s, "/api/search?q=reservado").await.1, json!([]));
    assert_hidden(&s, true).await;
    for (method, path) in [("GET", "/api/locked"), ("GET", "/api/locked/chats"), ("POST", "/api/locked/close"), ("POST", "/api/locked/open")] {
        assert_eq!(call(&s, method, path, json!({}), true).await.0, 404, "{path} para o MCP");
    }
    assert_eq!(call(&s, "POST", &format!("/api/chats/{}/lock", path_of(SHOWN)), json!({ "locked": true }), true).await.0, 404, "MCP não tranca");

    // Sair da pasta tranca de novo; destrancar só com ela aberta.
    assert_eq!(post(&s, "/api/locked/close", json!({})).await.1["open"], false);
    assert_hidden(&s, false).await;
    assert_eq!(post(&s, "/api/locked/open", json!({ "code": right })).await.0, 200);
    assert_eq!(post(&s, &format!("{chat}/lock"), json!({ "locked": false })).await.0, 200);
    post(&s, "/api/locked/close", json!({})).await;
    assert_eq!(get(&s, "/api/chats").await.1.as_array().unwrap().len(), 3);
    assert_eq!(get(&s, "/api/search?q=reservado").await.1.as_array().unwrap().len(), 1);
    s.shutdown().await;
}

/// Argumentos obrigatórios da ferramenta, com valores que passam pela validação.
fn required_args(schema: &Value) -> Value {
    let mut args = json!({});
    for key in schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let field = &schema["properties"][key];
        args[key] = match (key, field["type"].as_str()) {
            ("id", Some("string")) => json!("M1"),
            ("quando", _) => json!("2099-05-01T10:00:00-03:00"),
            ("telefone", _) => json!("5511900000003"),
            _ if field["enum"].is_array() => field["enum"][0].clone(),
            (_, Some("object")) => required_args(field),
            (_, Some("array")) => json!(vec![if field["items"]["type"] == "object" { required_args(&field["items"]) } else { json!("x") }; 2]),
            (_, Some("integer" | "number")) => json!(1),
            (_, Some("boolean")) => json!(true),
            _ => json!("x"),
        };
    }
    args
}

/// Toda ferramenta do MCP responde para a trancada o mesmo que para um número sem conversa, com a pasta aberta.
#[tokio::test]
async fn mcp_responde_como_se_a_trancada_nao_existisse() {
    let r = Rig::new("mcp");
    let s = server(&r.dir.join("a"), &r.app_lock(), &r.open()).await;
    let right = test_password();
    post(&s, "/api/locked/code", json!({ "code": right })).await;
    s.state.store.set_locked(HIDDEN, true).unwrap();
    assert_eq!(post(&s, "/api/locked/open", json!({ "code": right })).await.0, 200);
    let file = r.dir.join("mcp.json");
    crate::mcp::write_file(&file, &crate::mcp::McpInfo { port: s.port, token: s.token.clone(), account: "t".into(), pid: 1, accounts: Vec::new() }).unwrap();
    tokio::task::spawn_blocking(move || {
        let client = crate::mcp_server::Client::new(file);
        let rpc = |method: &str, params: Value| crate::mcp_server::handle(&client, &json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })).unwrap()["result"].clone();
        let tools = rpc("tools/list", json!({}))["tools"].as_array().unwrap().clone();
        let mut compared = 0;
        for tool in &tools {
            let name = tool["name"].as_str().unwrap();
            let ask = |jid: &str| {
                let mut args = required_args(&tool["inputSchema"]);
                if args["jid"].is_string() {
                    args["jid"] = json!(jid);
                }
                if name == "atualizar_conversa" {
                    args["fixada"] = json!(true);
                }
                rpc("tools/call", json!({ "name": name, "arguments": args })).to_string()
            };
            let answer = ask(HIDDEN);
            assert!(!answer.contains(TEXT) && !answer.contains("Nome 5511900000001"), "{name}: {answer}");
            assert_eq!(answer, ask(UNKNOWN), "{name}");
            compared += usize::from(tool["inputSchema"]["properties"]["jid"].is_object());
        }
        assert!(compared > 25, "só {compared} ferramentas receberam o jid");
        let profile = rpc("tools/call", json!({ "name": "perfil_contato", "arguments": { "jid": HIDDEN } }));
        assert_eq!(profile["content"][0]["text"], r#"{"conversa":null,"perfil":{"erro":"Conversa não encontrada."}}"#);
        // Trancada como destino de uma mensagem de outra conversa.
        let forward = |to: &str| rpc("tools/call", json!({ "name": "encaminhar_mensagem", "arguments": { "jid": SHOWN, "id": "M1", "para": to } })).to_string();
        assert_eq!(forward(HIDDEN), forward(UNKNOWN));
    })
    .await
    .unwrap();
    s.shutdown().await;
}

/// O mesmo direto na API, com o token: em toda rota que recebe um jid, e nos caminhos que não existem, status, corpo e
/// cabeçalhos são os mesmos.
#[tokio::test]
async fn token_do_mcp_nao_distingue_trancada_de_inexistente() {
    let r = Rig::new("oraculo");
    let s = server(&r.dir.join("a"), &r.app_lock(), &r.open()).await;
    let code = test_password();
    post(&s, "/api/locked/code", json!({ "code": code })).await;
    s.state.store.set_locked(HIDDEN, true).unwrap();
    // Com foto guardada, para a rota da foto ter o que entregar.
    std::fs::create_dir_all(r.dir.join("a/photos")).unwrap();
    std::fs::write(r.dir.join("a/photos/foto.jpg"), b"\xff\xd8xx").unwrap();
    s.state.store.set_photo(HIDDEN, Some("foto.jpg"), None).unwrap();
    let answer = async |method: &'static str, path: &str, body: &Value, mcp: bool| {
        let (url, token, body) = (format!("http://127.0.0.1:{}{path}", s.port), mcp.then(|| s.token.clone()), body.to_string());
        tokio::task::spawn_blocking(move || {
            let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().http_status_as_error(false).proxy(None).allow_non_standard_methods(true).build());
            let mut req = ureq::http::Request::builder().method(method).uri(&url).header("content-type", "application/json");
            if let Some(t) = &token {
                req = req.header("x-inbox-token", t);
            }
            let mut res = if method == "GET" { agent.run(req.body(()).unwrap()) } else { agent.run(req.body(body).unwrap()) }.unwrap();
            let mut headers: Vec<String> = res.headers().iter().filter(|(name, _)| *name != "date").map(|(name, value)| format!("{name}: {value:?}")).collect();
            headers.sort();
            (res.status().as_u16(), headers, res.body_mut().read_to_string().unwrap())
        })
        .await
        .unwrap()
    };
    let all = |jid: &str| {
        let (x, shown) = (path_of(jid), format!("/api/chats/{}", path_of(SHOWN)));
        let mut all = routes_of(jid);
        for path in ["contacts/{x}", "contacts/{x}/a", "chats/{x}", "chats/{x}/a/b", "chats/{x}/XX", "chats/{x}/nada", "photo/{x}?full", "photo/{x}/a", "profile/{x}/a", "media/{x}", "media/{x}/M1/a/b", "transcribe/{x}", "translations/{x}/a/b", "chat-language/{x}/a", "nada/{x}"] {
            for method in ["GET", "POST", "PUT", "PATCH", "DELETE"] {
                all.push((method, format!("/api/{}", path.replace("{x}", &x)), json!({})));
            }
        }
        all.push(("POST", "/api/open-chat".into(), json!({ "jid": jid })));
        all.push(("POST", "/api/translate".into(), json!({ "jid": jid, "text": "oi" })));
        all.push(("POST", format!("{shown}/forward"), json!({ "id": "M1", "to": jid })));
        for id in ["M1", "nada"] {
            all.push(("POST", format!("{shown}/sticker"), json!({ "chatJid": jid, "id": id })));
            all.push(("POST", format!("{shown}/send"), json!({ "text": "oi", "quotedId": id, "quotedChat": jid })));
        }
        all
    };
    for open in [false, true] {
        if open {
            assert_eq!(post(&s, "/api/locked/open", json!({ "code": code })).await.0, 200);
        }
        for ((method, a, body_a), (_, b, body_b)) in all(HIDDEN).into_iter().zip(all(UNKNOWN)) {
            assert_eq!(answer(method, &a, &body_a, true).await, answer(method, &b, &body_b, true).await, "{method} {a} {body_a} (pasta aberta: {open})");
        }
        assert!(!s.state.store.has_chat(UNKNOWN).unwrap(), "comparar criou a conversa");
    }
    // Para a tela com a pasta fechada, a foto trancada é igual à de quem não tem foto.
    post(&s, "/api/locked/close", json!({})).await;
    let photo = async |jid: &str| answer("GET", &format!("/api/photo/{}", path_of(jid)), &Value::Null, false).await;
    assert_eq!(photo(HIDDEN).await, photo(UNKNOWN).await);
    // Conversa comum continua funcionando com o token.
    assert_eq!(answer("GET", &format!("/api/chats/{}/messages", path_of(SHOWN)), &Value::Null, true).await.0, 200);
    s.shutdown().await;
}

#[tokio::test]
async fn bloquear_o_app_fecha_a_pasta_e_cada_conta_tem_a_sua() {
    let r = Rig::new("bloqueio");
    let (lock, chat_lock) = (r.app_lock(), r.open());
    let (a, b) = (server(&r.dir.join("a"), &lock, &chat_lock).await, server(&r.dir.join("b"), &lock, &chat_lock).await);
    let (code, password) = (test_password(), test_password());
    let mut other = b.events();
    post(&a, "/api/locked/code", json!({ "code": code })).await;
    assert!(other.try_recv().unwrap().sse().starts_with("event: reload\n"), "a outra conta não soube do código");
    lock.set_password(&String::new(), &password).unwrap();
    let open = async |s: &Running| post(s, "/api/locked/open", json!({ "code": code })).await.0;

    // Um código para as duas contas, mas abrir a pasta de uma não abre a da outra.
    assert_eq!(get(&b, "/api/locked").await.1["defined"], true);
    assert_eq!(open(&a).await, 200);
    assert!(a.state.folder_open() && !b.state.folder_open());
    assert_eq!(open(&b).await, 200);
    assert!(a.state.folder_open() && b.state.folder_open());

    // Bloqueia e desbloqueia sem nenhum pedido no meio: as duas ficam fechadas.
    assert_eq!(post(&a, "/api/lock/lock", json!({})).await.1["locked"], true);
    assert_eq!(open(&a).await, 423, "bloqueado, nem o código certo abre");
    lock.unlock(&password).unwrap();
    assert!(!a.state.folder_open() && !b.state.folder_open());

    // O mesmo pelo tempo parado.
    assert_eq!(open(&a).await, 200);
    r.pass(16 * MIN);
    assert!(!a.state.folder_open());
    lock.unlock(&password).unwrap();
    assert!(!a.state.folder_open());
    a.shutdown().await;
    b.shutdown().await;
}

#[tokio::test]
async fn evento_de_trancada_so_sai_com_a_pasta_aberta_e_nunca_para_o_mcp() {
    let r = Rig::new("eventos");
    let s = server(&r.dir.join("a"), &r.app_lock(), &r.open()).await;
    let app = s.state.clone();
    let code = test_password();
    app.chat_lock.define(&code).unwrap();
    app.store.set_locked(HIDDEN, true).unwrap();
    // O LID do contato aponta para a mesma conversa.
    app.store.map_lid("77@lid", HIDDEN).unwrap();
    let mut desktop = s.events();
    let send = || {
        let (chat, message) = (app.store.get_chat(HIDDEN).unwrap(), app.store.get_message(HIDDEN, "M1").unwrap());
        app.broadcast("chat", &chat);
        app.broadcast("message", &json!({ "message": message, "chat": chat }));
        app.broadcast("update", &json!({ "message": message, "chat": null }));
        app.broadcast("remove", &json!({ "chatJid": HIDDEN, "id": "M1", "chat": null }));
        app.broadcast("reminder", &json!({ "chat": chat, "reminder": { "text": "ligar" } }));
        app.broadcast("presence", &json!({ "jid": "77@lid", "state": "composing" }));
        app.broadcast("transcript", &json!({ "chatJid": HIDDEN, "id": "M1", "text": TEXT }));
    };
    send();
    app.broadcast("chat", &app.store.get_chat(SHOWN).unwrap());
    let first = desktop.try_recv().unwrap();
    assert!(first.sse().contains(SHOWN), "saiu evento de trancada com a pasta fechada");
    assert!(desktop.try_recv().is_err());

    assert_eq!(post(&s, "/api/locked/open", json!({ "code": code })).await.0, 200);
    assert!(desktop.try_recv().unwrap().sse().contains("event: locked-folder\n"));
    let mut mcp = crate::http::events(&app, false, true).into_body().into_data_stream();
    let mut next = async || String::from_utf8(tokio_stream::StreamExt::next(&mut mcp).await.unwrap().unwrap().to_vec()).unwrap();
    assert!(next().await.starts_with("event: state\n"));
    // Lido antes de trancar: a cópia que ficou para o Claude abrir sai junto.
    let copy = crate::mcp_server::media_dir().join("teste-da-tranca");
    std::fs::create_dir_all(&copy).unwrap();
    std::fs::write(copy.join("contrato.txt"), TEXT).unwrap();
    send();
    assert_eq!(std::iter::from_fn(|| desktop.try_recv().ok()).count(), 7);
    app.broadcast("ping", &1);
    assert!(next().await.starts_with("event: ping\n"), "o MCP recebeu evento de trancada");
    let _ = std::iter::from_fn(|| desktop.try_recv().ok()).count();

    // Trancar avisa a tela e o desktop com a pasta fechada, já com a marca gravada; o MCP só vê o `reload`, nem que a pasta fechou.
    post(&s, "/api/locked/close", json!({})).await;
    assert_eq!(post(&s, &format!("/api/chats/{}/lock", path_of(SHOWN)), json!({ "locked": true })).await.0, 200);
    let sent: Vec<String> = std::iter::from_fn(|| desktop.try_recv().ok()).map(|e| e.sse().to_string()).collect();
    assert!(sent.len() == 3 && sent[1].contains("event: chat-hidden\n") && sent[1].contains(SHOWN) && sent[2].starts_with("event: reload\n"), "{sent:?}");
    assert!(next().await.starts_with("event: reload\n"), "o MCP soube da pasta ou de qual conversa foi trancada");
    assert!(!copy.exists(), "a cópia do documento ficou na pasta temporária");
    s.shutdown().await;
}

/// Foto e mídia de trancada não ficam no cache do navegador, e trancar esvazia o que já estava nele.
#[tokio::test]
async fn navegador_nao_guarda_foto_nem_midia_de_trancada() {
    let r = Rig::new("cache");
    let dir = r.dir.join("a");
    let s = server(&dir, &r.app_lock(), &r.open()).await;
    let store = &s.state.store;
    std::fs::create_dir_all(dir.join("photos")).unwrap();
    let media = Some(json!({ "type": "image", "mediaKey": "", "mimetype": "image/jpeg", "size": 4 }).to_string());
    for jid in [HIDDEN, SHOWN] {
        std::fs::write(dir.join("photos").join("foto.jpg"), b"\xff\xd8xx").unwrap();
        store.set_photo(jid, Some("foto.jpg"), None).unwrap();
        store.add_message(&IncomingMessage { kind: "image".into(), media: media.clone(), ..message(jid, "IMG", "") }, true).unwrap();
        crate::media::cache_media(&dir.join("media"), jid, "IMG", "image/jpeg", b"\xff\xd8xx").await.unwrap();
    }
    let header = async |method: &'static str, path: String, body: Value, name: &'static str| {
        let url = format!("http://127.0.0.1:{}{path}", s.port);
        tokio::task::spawn_blocking(move || {
            let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build());
            let req = ureq::http::Request::builder().method(method).uri(&url).header("content-type", "application/json");
            let res = if method == "GET" { agent.run(req.body(()).unwrap()) } else { agent.run(req.body(body.to_string()).unwrap()) }.unwrap();
            assert_eq!(res.status().as_u16(), 200, "{url}");
            res.headers().get(name).map(|v| v.to_str().unwrap().to_string())
        })
        .await
        .unwrap()
    };
    let code = test_password();
    post(&s, "/api/locked/code", json!({ "code": code })).await;
    let lock = async |locked: bool| header("POST", format!("/api/chats/{}/lock", path_of(HIDDEN)), json!({ "locked": locked }), "clear-site-data").await;
    assert_eq!(lock(true).await.as_deref(), Some("\"cache\""));
    post(&s, "/api/locked/open", json!({ "code": code })).await;
    for path in ["photo/{jid}", "media/{jid}/IMG"] {
        let cache = async |jid: &str| header("GET", format!("/api/{}", path.replace("{jid}", &path_of(jid))), Value::Null, "cache-control").await.unwrap();
        assert_eq!(cache(HIDDEN).await, "no-store", "{path}");
        assert!(cache(SHOWN).await.starts_with("private, max-age="), "{path}");
    }
    assert_eq!(lock(false).await, None);
    s.shutdown().await;
}

#[tokio::test]
async fn chamada_de_trancada_nao_mostra_quem_e() {
    let r = Rig::new("chamada");
    let s = server(&r.dir.join("a"), &r.app_lock(), &r.open()).await;
    s.state.store.set_locked(HIDDEN, true).unwrap();
    let mut call = Call { id: "1".into(), peer: HIDDEN.into(), chat_jid: HIDDEN.into(), name: Some("Nome".into()), direction: CallDirection::In, state: CallPhase::Ringing, muted: false, started_at: None, end_reason: None, video: false, peer_camera_off: false, camera: inbox_core::calls::OwnCamera::Off, camera_reason: None, video_request: None };
    assert!(s.state.call_view(&call, true).is_none());
    assert_eq!(s.state.call_view(&call, false).unwrap()["name"], "Nome");
    call.state = CallPhase::Active;
    let view = s.state.call_view(&call, true).unwrap().to_string();
    assert!(!view.contains("Nome") && !view.contains("5511900000001"));
    call.chat_jid = SHOWN.into();
    call.state = CallPhase::Ringing;
    assert!(s.state.call_view(&call, true).is_some());
    s.shutdown().await;
}
