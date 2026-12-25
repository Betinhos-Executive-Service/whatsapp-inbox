use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

use super::*;

const MIN: u64 = 60_000;

struct Rig {
    file: PathBuf,
    time: Arc<AtomicU64>,
}

impl Rig {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("inbox-lock-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self { file: dir.join(FILE), time: Arc::new(AtomicU64::new(1_000)) }
    }
    fn open(&self) -> Arc<AppLock> {
        let time = self.time.clone();
        AppLock::open(self.file.clone(), Arc::new(move || time.load(SeqCst)))
    }
    fn pass(&self, ms: u64) {
        self.time.fetch_add(ms, SeqCst);
    }
}

#[test]
fn sem_senha_nada_bloqueia() {
    let r = Rig::new("sem");
    let l = r.open();
    l.lock_now();
    r.pass(1_000 * MIN);
    assert_eq!(l.status(), LockStatus { enabled: false, locked: false, auto_lock_minutes: 0, retry_after_ms: None });
    assert!(matches!(l.unlock("x"), Err(LockError::NoPassword)));
    assert!(matches!(l.set_password("", "curta"), Err(LockError::Short)));
    assert!(!r.file.exists());
}

#[test]
fn trocar_e_remover_pedem_a_senha_atual() {
    let r = Rig::new("trocar");
    let l = r.open();
    l.set_password("", "primeira").unwrap();
    assert!(!l.locked());
    assert!(matches!(l.set_password("errada", "segunda"), Err(LockError::Wrong(_))));
    r.pass(MIN);
    l.set_password("primeira", "segunda").unwrap();
    assert!(matches!(l.remove_password("primeira"), Err(LockError::Wrong(_))));
    assert!(l.status().enabled);
    r.pass(MIN);
    l.remove_password("segunda").unwrap();
    assert!(!l.status().enabled && !r.file.exists());
}

#[test]
fn espera_e_imposta_e_sobrevive_a_reabrir() {
    let r = Rig::new("espera");
    let l = r.open();
    l.set_password("", "segredo1").unwrap();
    l.lock_now();
    assert!(matches!(l.unlock("errada1"), Err(LockError::Wrong(1000))));
    // Antes do prazo nem a certa é conferida, e a tentativa não conta como erro.
    r.pass(999);
    assert!(matches!(l.unlock("segredo1"), Err(LockError::Wait(1))));
    r.pass(1);
    assert!(matches!(l.unlock("errada2"), Err(LockError::Wrong(2000))));
    // Fechar e abrir o app não zera a espera.
    let l = r.open();
    assert_eq!(l.status().retry_after_ms, Some(2000));
    r.pass(2000);
    assert!(l.locked());
    l.unlock("segredo1").unwrap();
    l.lock_now();
    assert!(matches!(l.unlock("errada3"), Err(LockError::Wrong(1000))), "o acerto zera a espera");
}

#[test]
fn bloqueia_ao_abrir_e_pelo_tempo_parado() {
    let r = Rig::new("parado");
    let l = r.open();
    l.set_password("", "segredo1").unwrap();
    l.set_auto_lock(5).unwrap();
    r.pass(4 * MIN);
    l.touch();
    r.pass(5 * MIN - 1);
    assert!(!l.locked());
    r.pass(1);
    // Mexer no mouse depois do prazo (volta da suspensão) não salva: já bloqueou.
    l.touch();
    assert!(l.locked());
    assert!(matches!(l.set_auto_lock(0), Err(LockError::Locked)));
    l.unlock("segredo1").unwrap();
    l.set_auto_lock(0).unwrap();
    r.pass(10_000 * MIN);
    assert!(!l.locked(), "nunca");
    let again = r.open().status();
    assert!(again.locked && again.auto_lock_minutes == 0);
}

#[test]
fn uso_depois_do_prazo_avisa_as_paginas() {
    let r = Rig::new("avisa");
    let l = r.open();
    l.set_password("", "segredo1").unwrap();
    let told = l.changed.subscribe();
    l.touch();
    assert!(!told.has_changed().unwrap());
    r.pass(DEFAULT_AUTO_LOCK * MIN);
    l.touch();
    assert!(told.has_changed().unwrap() && l.locked());
}

#[test]
fn arquivo_estragado_abre_bloqueado_e_se_recupera() {
    let r = Rig::new("estragado");
    r.open().set_password("", "segredo1").unwrap();
    let good = std::fs::read(&r.file).unwrap();
    for bad in [&b""[..], b"{}", b"\xff\xfe", &good[..good.len() / 2]] {
        std::fs::write(&r.file, bad).unwrap();
        let l = r.open();
        assert!(l.status().enabled && l.locked());
        for guess in ["", "segredo1"] {
            assert!(matches!(l.unlock(guess), Err(LockError::Unreadable)));
        }
        assert!(matches!(l.set_password("", "outra123"), Err(LockError::Unreadable)));
        // Falha de leitura passageira: com o arquivo de volta, a senha vale sem reabrir o app.
        std::fs::write(&r.file, &good).unwrap();
        l.unlock("segredo1").unwrap();
    }
    std::fs::remove_file(&r.file).unwrap();
    assert!(!r.open().status().enabled, "ausente = sem senha");
}

#[test]
fn arquivo_que_volta_traz_a_espera() {
    let r = Rig::new("volta");
    let l = r.open();
    l.set_password("", "segredo1").unwrap();
    assert!(matches!(l.unlock("errada1"), Err(LockError::Wrong(1000))));
    let good = std::fs::read(&r.file).unwrap();
    std::fs::write(&r.file, b"{").unwrap();
    let l = r.open();
    std::fs::write(&r.file, good).unwrap();
    assert!(matches!(l.unlock("segredo1"), Err(LockError::Wait(1000))));
}

#[test]
fn tentativas_em_paralelo_contam_uma_a_uma() {
    let r = Rig::new("paralelo");
    let l = r.open();
    l.set_password("", "segredo1").unwrap();
    l.lock_now();
    let tries: Vec<_> = (0..8).map(|i| (l.clone(), format!("errada{i}"))).map(|(l, p)| std::thread::spawn(move || l.unlock(&p))).collect();
    let results: Vec<_> = tries.into_iter().map(|t| t.join().unwrap()).collect();
    assert_eq!(results.iter().filter(|r| matches!(r, Err(LockError::Wrong(1000)))).count(), 1, "{results:?}");
    assert_eq!(results.iter().filter(|r| matches!(r, Err(LockError::Wait(_)))).count(), 7, "{results:?}");
}

#[test]
fn so_chamada_feita_ou_atendida_usa_o_microfone() {
    let mut call = Call { id: "1".into(), peer: String::new(), chat_jid: String::new(), name: None, direction: inbox_core::calls::CallDirection::In, state: CallPhase::Ringing, muted: false, started_at: None, end_reason: None };
    for (state, holds) in [(CallPhase::Ringing, false), (CallPhase::Calling, true), (CallPhase::Connecting, true), (CallPhase::Active, true), (CallPhase::Ended, false)] {
        call.state = state;
        assert_eq!(mic_in_use(&call), holds, "{state:?}");
    }
}

mod http {
    use super::*;
    use crate::{Config, Running, start};
    use inbox_core::inputs::IncomingMessage;

    async fn server(dir: &Path, lock: &Arc<AppLock>) -> Running {
        let cfg = Config { port: 0, data_dir: dir.into(), dist_dir: dir.join("dist"), wa_disabled: true, mcp_entry: None, mcp_file: dir.join("mcp.json"), audio: None, lock: Some(lock.clone()) };
        start(cfg).await.unwrap()
    }

    fn seed(s: &Running) {
        let jid = "5511900000001@s.whatsapp.net".to_string();
        let m = IncomingMessage { chat_jid: jid.clone(), raw_jid: jid, id: "M1".into(), at: 1_000, text: "oi".into(), kind: "text".into(), ..Default::default() };
        s.state.store.add_message(&m, true).unwrap();
    }

    /// Pedido à API; com `token`, como o processo MCP faz.
    async fn call(s: &Running, method: &'static str, path: &str, body: Value, token: bool) -> (u16, Value) {
        let (url, token) = (format!("http://127.0.0.1:{}{path}", s.port), token.then(|| s.token.clone()));
        tokio::task::spawn_blocking(move || {
            let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build());
            let mut res = if method == "GET" {
                let mut req = agent.get(&url);
                if let Some(t) = &token {
                    req = req.header("x-inbox-token", t);
                }
                req.call().unwrap()
            } else {
                agent.post(&url).header("content-type", "application/json").send(body.to_string()).unwrap()
            };
            (res.status().as_u16(), serde_json::from_str(&res.body_mut().read_to_string().unwrap()).unwrap_or(Value::Null))
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn rotas_valem_para_todas_as_contas_e_o_mcp_segue() {
        let r = Rig::new("rotas");
        let dir = r.file.parent().unwrap().to_path_buf();
        let lock = r.open();
        let (a, b) = (server(&dir.join("a"), &lock).await, server(&dir.join("b"), &lock).await);
        seed(&a);
        let mut events = b.events();
        let post = |s, action: &'static str, body| call(s, "POST", action, body, false);

        assert_eq!(call(&a, "GET", "/api/lock", Value::Null, false).await, (200, json!({ "enabled": false, "locked": false, "autoLockMinutes": 0 })));
        assert_eq!(post(&a, "/api/lock/lock", json!({})).await.1["locked"], false);
        assert_eq!(post(&a, "/api/lock/password", json!({ "password": "12345" })).await.0, 400);
        let (status, set) = post(&a, "/api/lock/password", json!({ "password": "segredo1" })).await;
        assert_eq!((status, &set), (200, &json!({ "enabled": true, "locked": false, "autoLockMinutes": 15 })));
        assert_eq!(post(&a, "/api/lock/auto", json!({ "minutes": 7 })).await.0, 400);
        assert_eq!(post(&a, "/api/lock/auto", json!({ "minutes": 5 })).await.1["autoLockMinutes"], 5);
        assert_eq!(post(&a, "/api/lock/nada", json!({})).await.0, 404);

        // Bloqueou na conta A: a B fica bloqueada e a página dela é avisada.
        assert_eq!(post(&a, "/api/lock/lock", json!({})).await.1["locked"], true);
        assert_eq!(call(&b, "GET", "/api/lock", Value::Null, false).await.1["locked"], true);
        let told = async { while !events.recv().await.unwrap().contains("\"locked\":true") {} };
        tokio::time::timeout(std::time::Duration::from_secs(5), told).await.expect("evento lock na outra conta");

        // MCP (com o token) continua lendo, e nada do que sai tem senha ou verificador.
        let (status, chats) = call(&a, "GET", "/api/chats", Value::Null, true).await;
        assert_eq!((status, chats.as_array().map(Vec::len)), (200, Some(1)));
        assert_eq!(call(&a, "POST", "/api/chats/5511900000001%40s.whatsapp.net/read", json!({}), true).await.0, 200);
        let (_, state) = call(&a, "GET", "/api/state", Value::Null, true).await;
        let (status, wrong) = post(&b, "/api/lock/unlock", json!({ "password": "errada99" })).await;
        assert_eq!((status, wrong["retryAfterMs"].as_u64()), (401, Some(1000)));
        let (status, wait) = post(&a, "/api/lock/unlock", json!({ "password": "segredo1" })).await;
        assert_eq!((status, wait["retryAfterMs"].as_u64()), (429, Some(1000)));
        for v in [&set, &state, &wrong, &wait] {
            let text = v.to_string();
            for secret in ["segredo1", "errada99", "verifier", "salt", "app-lock"] {
                assert!(!text.contains(secret), "{secret} em {text}");
            }
        }
        r.pass(1000);
        assert_eq!(post(&b, "/api/lock/unlock", json!({ "password": "segredo1" })).await.1["locked"], false);
        assert_eq!(call(&a, "GET", "/api/lock", Value::Null, false).await.1["locked"], false);
        a.shutdown().await;
        b.shutdown().await;
    }

    /// Página de outro site aberta no navegador: não apaga, não bloqueia e não gasta tentativas de senha.
    #[tokio::test]
    async fn outra_origem_nao_mexe_no_bloqueio() {
        let r = Rig::new("origem");
        let lock = r.open();
        let s = server(&r.file.parent().unwrap().join("a"), &lock).await;
        seed(&s);
        lock.set_password("", "segredo1").unwrap();
        let own = format!("http://127.0.0.1:{}", s.port);
        let json = "application/json";
        for action in ["forgot", "unlock"] {
            // `no-cors` e formulário só mandam text/plain ou form; com JSON o navegador sempre manda o Origin.
            for (origin, content_type, status) in [("https://mau.example", json, 403), ("null", json, 403), ("http://127.0.0.1:1", json, 403), (own.as_str(), "text/plain", 415)] {
                let req = ureq::post(format!("{own}/api/lock/{action}")).config().http_status_as_error(false).proxy(None).build();
                let req = req.header("origin", origin).header("content-type", content_type);
                let got = tokio::task::spawn_blocking(move || req.send(r#"{"confirm":"APAGAR","password":"errada99"}"#).unwrap().status().as_u16()).await.unwrap();
                assert_eq!(got, status, "{action} de {origin}");
            }
        }
        let st = lock.status();
        assert!(st.enabled && !st.locked && st.retry_after_ms.is_none());
        assert_eq!(s.state.store.list_chats(10).unwrap().len(), 1);
        s.shutdown().await;
    }

    #[tokio::test]
    async fn tela_bloqueada_nao_recebe_conversa_nem_perde_o_bloqueio() {
        let r = Rig::new("eventos");
        let lock = r.open();
        let s = server(&r.file.parent().unwrap().join("a"), &lock).await;
        let mut body = crate::http::events(&s.state, true).into_body().into_data_stream();
        let mut next = async || String::from_utf8(tokio_stream::StreamExt::next(&mut body).await.unwrap().unwrap().to_vec()).unwrap();
        assert!(next().await.starts_with("event: lock\n"));
        s.state.broadcast("chat", &"Mariana");
        s.state.broadcast("lock", &lock.status());
        assert!(next().await.starts_with("event: lock\n"));
        // Mais eventos do que a fila guarda: o bloqueio pode estar entre os perdidos e vai de novo.
        for _ in 0..3000 {
            s.state.broadcast("chat", &"Mariana");
        }
        let resent = tokio::time::timeout(std::time::Duration::from_secs(5), next()).await.unwrap();
        assert!(resent.starts_with("event: lock\n"), "{resent}");
        s.shutdown().await;
    }

    #[tokio::test]
    async fn outro_site_nao_embute_o_app() {
        let r = Rig::new("moldura");
        let dir = r.file.parent().unwrap().to_path_buf();
        std::fs::create_dir_all(dir.join("dist")).unwrap();
        std::fs::write(dir.join("dist/index.html"), "<p>").unwrap();
        let s = server(&dir, &r.open()).await;
        let page = crate::http::static_file(&s.state, &axum::http::Method::GET, &Default::default(), "/").await.unwrap_or_else(|_| panic!("index"));
        assert_eq!(page.headers()["x-frame-options"], "SAMEORIGIN");
        s.shutdown().await;
    }

    #[tokio::test]
    async fn esqueci_so_apaga_a_senha_depois_de_sair_de_todas() {
        let r = Rig::new("esqueci");
        let dir = r.file.parent().unwrap().to_path_buf();
        let lock = r.open();
        lock.expect_account(&dir.join("c"));
        let copies = dir.join("avatars");
        std::fs::create_dir_all(&copies).unwrap();
        std::fs::write(copies.join("x.jpg"), "dado").unwrap();
        lock.erase_on_forget(copies.clone());
        lock.erase_on_forget(dir.join("nunca-existiu"));
        let (a, b) = (server(&dir.join("a"), &lock).await, server(&dir.join("b"), &lock).await);
        let leftovers = |s: &Running| ["envios.log", "envios.log.1", "conexao.log", "media/x.jpg", "photos/x.jpg", "transcripts/x.txt", "personas/x.json", "translations/x.json"].map(|f| s.state.data_dir.join(f));
        for s in [&a, &b] {
            seed(s);
            for f in leftovers(s) {
                std::fs::create_dir_all(f.parent().unwrap()).unwrap();
                std::fs::write(f, "dado").unwrap();
            }
        }
        let forgot = json!({ "confirm": "APAGAR" });
        let chats = |s: &Running| s.state.store.list_chats(10).unwrap().len();
        assert_eq!(call(&a, "POST", "/api/lock/forgot", forgot.clone(), false).await.0, 409, "sem senha não apaga nada");
        assert_eq!(chats(&a), 1);
        lock.set_password("", "segredo1").unwrap();
        lock.lock_now();
        // A conta C não subiu: não dá para sair dela, então nada muda.
        assert_eq!(call(&a, "POST", "/api/lock/forgot", forgot.clone(), false).await.0, 409);
        assert!(lock.locked() && chats(&a) == 1);
        lock.account_removed(&dir.join("c"));

        assert_eq!(call(&a, "POST", "/api/lock/forgot", json!({}), false).await.0, 400, "sem a palavra digitada");

        // Falha ao sair de uma conta: a senha fica e nenhuma conta perde dados.
        let failed = lock.forget(|app: Shared| async move { if app.data_dir.ends_with("b") { anyhow::bail!("falhou") } else { Ok(()) } }).await;
        assert!(matches!(failed, Err(LockError::Other(_))) && lock.locked() && r.file.exists());
        assert!(chats(&a) == 1 && chats(&b) == 1 && leftovers(&a).iter().all(|f| f.exists()) && copies.exists());

        let (status, done) = call(&a, "POST", "/api/lock/forgot", forgot, false).await;
        assert_eq!((status, done), (200, json!({ "enabled": false, "locked": false, "autoLockMinutes": 0 })));
        assert!(!copies.exists());
        assert!(!r.file.exists() && chats(&a) == 0 && chats(&b) == 0);
        for f in leftovers(&a).iter().chain(&leftovers(&b)) {
            assert!(!f.exists(), "{f:?}");
        }
        a.shutdown().await;
        b.shutdown().await;
    }
}
