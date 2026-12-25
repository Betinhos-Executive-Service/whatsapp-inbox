//! Fachada `Ai` com um `Store` real em arquivo temporário e servidores falsos (nenhuma chamada externa).

mod comum;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use comum::*;
use inbox_ai::pricing::TokenUsage;
use inbox_ai::service::{Ai, AiHost, AiPrefs};
use inbox_core::Store;
use inbox_core::inputs::IncomingMessage;
use serde_json::{Value, json};

const JID: &str = "5511988887777@s.whatsapp.net";

struct Host {
    eventos: Mutex<Vec<(String, Value)>>,
    prefs: AiPrefs,
}

#[async_trait]
impl AiHost for Host {
    fn emit(&self, event: &str, payload: Value) {
        self.eventos.lock().unwrap().push((event.into(), payload));
    }
    fn prefs(&self) -> AiPrefs {
        self.prefs
    }
    async fn read_media(&self, _jid: &str, _id: &str) -> anyhow::Result<(Vec<u8>, String)> {
        anyhow::bail!("sem mídia no teste")
    }
}

fn pasta(nome: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("inbox-ai-{nome}-{}", std::process::id()));
    std::fs::remove_dir_all(&d).ok();
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn ai_com_conversa(nome: &str, prefs: AiPrefs) -> (Arc<Ai>, Arc<Host>, std::path::PathBuf) {
    let dir = pasta(nome);
    let store = Arc::new(Store::open(dir.join("inbox.db").to_str().unwrap()).unwrap());
    let agora = inbox_ai::js::now_ms();
    for (i, (de_mim, texto)) in [(false, "Oi, preciso de um carro amanhã às 7h"), (true, "Bom dia! Já confirmo o valor."), (false, "Qual o valor para 2 pessoas?")].iter().enumerate() {
        let m = IncomingMessage { chat_jid: JID.into(), id: format!("m{i}"), from_me: *de_mim, at: agora - (10 - i as i64) * 60_000, text: (*texto).into(), kind: "text".into(), raw_jid: JID.into(), ..Default::default() };
        store.add_message(&m, false).unwrap();
    }
    store.set_setting("jev_api_key", Some("jev-key")).unwrap();
    let host = Arc::new(Host { eventos: Mutex::new(vec![]), prefs });
    let mut ai = Ai::new(store, dir.join("dados"), host.clone(), None);
    ai.env = Arc::new(|_| None);
    (Arc::new(ai), host, dir)
}

const LIGADO: AiPrefs = AiPrefs { use_ai_classify: true, use_persona: true };

fn resposta_jev(etiqueta: &str) -> Reply {
    reply_from(&json!({ "status": 200, "body": { "answers": {
        "etiqueta": { "type": "choice", "choice": etiqueta, "confidence": 0.82 },
        "responder": { "type": "noul", "noul": 0.9 },
        "urgente": { "type": "noul", "noul": 0.7 },
        "prioridade": { "type": "choice", "choice": "alta" } }, "usage": { "input_tokens": 1000, "output_tokens": 50 } } }))
}

#[tokio::test]
async fn classificar_grava_etiqueta_custo_e_avisa_a_tela() {
    let (mut ai, host, dir) = ai_com_conversa("classifica", LIGADO);
    let fake = fake(vec![resposta_jev("Cotação")]).await;
    Arc::get_mut(&mut ai).unwrap().jev.base_url = Some(fake.base.clone());
    let etiqueta = ai.store.list_labels().unwrap().into_iter().find(|l| l.name == "Cotação").map(|l| l.name).expect("etiqueta padrão Cotação");
    assert_eq!(etiqueta, "Cotação");

    let chat = ai.classify(JID).await.unwrap().expect("conversa");
    let v = serde_json::to_value(&chat).unwrap();
    assert_eq!(v["label"], "Cotação");
    assert_eq!(v["ai"]["label"], "Cotação");
    assert_eq!(v["ai"]["priority"], "alta");
    assert!(chat.ai_error.is_none());

    let uso = serde_json::to_value(ai.usage(None, None).unwrap()).unwrap();
    assert_eq!(uso["totals"]["calls"], 1);
    assert_eq!(uso["totals"]["failures"], 0);
    assert_eq!(uso["totals"]["inputTokens"], 1000);
    let custo = uso["totals"]["costUsd"].as_f64().unwrap();
    let esperado = inbox_ai::pricing::estimate_cost_usd(inbox_ai::pricing::Provider::Jev, TokenUsage { input_tokens: 1000, output_tokens: 50, cached_tokens: 0 }, inbox_ai::js::now_ms(), Some("jev-1.13.0"));
    assert!((custo - esperado).abs() < 1e-12, "custo {custo} esperado {esperado}");
    assert!(host.eventos.lock().unwrap().iter().any(|(e, p)| e == "chat" && p["jid"] == JID));
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn classificar_com_erro_registra_falha_e_mensagem_em_portugues() {
    let (mut ai, _host, dir) = ai_com_conversa("erro", LIGADO);
    let fake = fake(vec![reply_from(&json!({ "status": 401, "body": { "error": { "message": "Invalid API key" } } }))]).await;
    Arc::get_mut(&mut ai).unwrap().jev.base_url = Some(fake.base.clone());
    let e = ai.classify(JID).await.unwrap_err().to_string();
    assert_eq!(e, "Jev não classificou: 401 Invalid API key");
    let chat = ai.store.get_chat(JID).unwrap().unwrap();
    assert_eq!(chat.ai_error.as_deref(), Some("Jev não classificou: 401 Invalid API key"));
    let uso = serde_json::to_value(ai.usage(None, None).unwrap()).unwrap();
    assert_eq!(uso["totals"]["failures"], 1);
    assert_eq!(uso["totals"]["costUsd"].as_f64().unwrap(), 0.0);
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn classificar_recusa_funcao_desligada_ou_sem_chave() {
    let (ai, _h, dir) = ai_com_conversa("desligada", AiPrefs { use_ai_classify: false, ..LIGADO });
    assert_eq!(ai.classify(JID).await.unwrap_err().to_string(), "A classificação por IA está desligada em Configurações › Geral › Funções.");
    std::fs::remove_dir_all(dir).ok();

    let (ai, _h, dir) = ai_com_conversa("sem-chave", LIGADO);
    ai.store.set_setting("jev_api_key", None).unwrap();
    assert_eq!(ai.classify(JID).await.unwrap_err().to_string(), "Configure a chave do Jev ou da DeepSeek em Configurações › IA.");
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn resumo_usa_a_deepseek_e_grava_o_uso_com_o_modelo() {
    let (mut ai, _h, dir) = ai_com_conversa("resumo", LIGADO);
    ai.store.set_setting("deepseek_api_key", Some("ds-key")).unwrap();
    let fake = fake(vec![reply_from(&json!({ "status": 200, "body": { "choices": [{ "message": { "content": "RESUMO: Cliente quer carro amanhã.\nPEDIDO: valor\nPROXIMO PASSO: cotar" } }], "usage": { "prompt_tokens": 800, "completion_tokens": 40, "prompt_cache_hit_tokens": 300 } } }))]).await;
    Arc::get_mut(&mut ai).unwrap().deepseek.endpoint = format!("{}/chat/completions", fake.base);
    let s = ai.summarize(JID).await.unwrap();
    assert_eq!(s.pedido, "valor");
    let uso = serde_json::to_value(ai.usage(None, Some("deepseek")).unwrap()).unwrap();
    assert_eq!(uso["totals"]["inputTokens"], 800);
    assert_eq!(uso["totals"]["cachedTokens"], 300);
    assert_eq!(uso["byKind"][0]["kind"], "resumo");
    // Sem texto na conversa não há chamada.
    assert_eq!(ai.summarize("nao@s.whatsapp.net").await.unwrap_err().to_string(), "Conversa não encontrada.");
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn estado_da_ia_e_ajustes() {
    let (ai, host, dir) = ai_com_conversa("estado", LIGADO);
    let s = ai.state();
    assert_eq!(s["provider"], "deepseek");
    assert_eq!(s["deepseek"]["configured"], false);
    assert_eq!(s["jev"]["contextMessages"], 30);
    assert_eq!(s["claude"]["options"]["backend"], "plan");
    ai.set_provider("claude").unwrap();
    ai.set_jev_context(Some(50)).unwrap();
    assert_eq!(ai.state()["provider"], "claude");
    assert_eq!(ai.state()["jev"]["contextMessages"], 50);
    assert!(host.eventos.lock().unwrap().iter().filter(|(e, _)| e == "ai").count() >= 2);
    let f = ai.state_fragment();
    assert_eq!(f["jev"]["configured"], true);
    assert_eq!(f["classifier"]["provider"], "jev");
    std::fs::remove_dir_all(dir).ok();
}

/// Mesmo fluxo do teste "botão Traduzir" de `tests/translate.test.ts`, mais o envio e o idioma do contato.
#[tokio::test]
async fn traducao_sob_demanda_automatica_e_envio() {
    let (mut ai, host, dir) = ai_com_conversa("traducao", LIGADO);
    let agora = inbox_ai::js::now_ms();
    for (id, texto) in [("EN1", "Hello, I need a car tomorrow at the airport please"), ("EN2", "Thanks for the booking, see you tomorrow at the hotel")] {
        let m = IncomingMessage { chat_jid: JID.into(), id: id.into(), from_me: false, at: agora - 1000, text: texto.into(), kind: "text".into(), raw_jid: JID.into(), ..Default::default() };
        ai.store.add_message(&m, false).unwrap();
    }
    // Sem IA configurada: o botão avisa e a automática não chama nada.
    assert!(ai.translate_message(JID, "EN1").await.unwrap_err().to_string().contains("Configure a IA"));
    ai.store.set_setting("deepseek_api_key", Some("ds-key")).unwrap();
    let corpo = |from: &str, text: &str| reply_from(&json!({ "status": 200, "body": { "choices": [{ "message": { "content": json!({ "from": from, "text": text }).to_string() } }], "usage": { "prompt_tokens": 50, "completion_tokens": 20 } } }));
    let fake = fake(vec![corpo("en", "Olá, preciso de um carro amanhã no aeroporto"), corpo("en", "Obrigado pela reserva"), corpo("pt", "Good morning, the driver is confirmed")]).await;
    Arc::get_mut(&mut ai).unwrap().deepseek.endpoint = format!("{}/chat/completions", fake.base);

    assert!(ai.translate_message(JID, "m1").await.unwrap_err().to_string().contains("Só mensagens recebidas com texto ou legenda"));
    let r = ai.translate_message(JID, "EN1").await.unwrap();
    assert_eq!(r, json!({ "from": "en", "text": "Olá, preciso de um carro amanhã no aeroporto" }));
    // Do cache na segunda vez: sem nova chamada.
    ai.translate_message(JID, "EN1").await.unwrap();
    assert_eq!(fake.requests().len(), 1);
    let pedido = fake.requests()[0]["body"].clone();
    assert_eq!(pedido["response_format"], json!({ "type": "json_object" }));
    assert_eq!(pedido["messages"][1]["content"], "Hello, I need a car tomorrow at the airport please");
    assert!(pedido["messages"][0]["content"].as_str().unwrap().starts_with("Você traduz mensagens de WhatsApp. Traduza para português."));

    // Automática: a conversa segue a opção geral (ligada por padrão).
    let chat = ai.store.get_chat(JID).unwrap().unwrap();
    let en2 = ai.store.get_message(JID, "EN2").unwrap().unwrap();
    ai.auto_translate(&chat, &en2, true).await;
    assert_eq!(ai.cached_translations(JID).await, json!({ "EN1": { "from": "en", "text": "Olá, preciso de um carro amanhã no aeroporto" }, "EN2": { "from": "en", "text": "Obrigado pela reserva" } }));
    let eventos: Vec<Value> = host.eventos.lock().unwrap().iter().filter(|(e, _)| e == "translation").map(|(_, v)| v.clone()).collect();
    assert_eq!(eventos.len(), 3);
    assert_eq!(eventos[2], json!({ "chatJid": JID, "id": "EN2", "from": "en", "text": "Obrigado pela reserva" }));

    // Envio: contato escreve em inglês; o campo traduz o português para ele.
    assert_eq!(ai.chat_language(JID), ("en".to_string(), false));
    assert_eq!(ai.translate_outgoing(JID, "Bom dia, o motorista está confirmado").await.unwrap(), json!({ "to": "en", "text": "Good morning, the driver is confirmed" }));
    let uso = serde_json::to_value(ai.usage(None, Some("deepseek")).unwrap()).unwrap();
    assert_eq!(uso["byKind"][0]["kind"], "traduzir");
    assert_eq!(uso["byKind"][0]["calls"], 3);
    assert_eq!(ai.state_fragment()["translate"]["lang"], "pt");
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn trancada_nao_chama_ia_nenhuma() {
    let (mut ai, host, dir) = ai_com_conversa("trancada", LIGADO);
    let agora = inbox_ai::js::now_ms();
    let audio = IncomingMessage { chat_jid: JID.into(), id: "A1".into(), at: agora, kind: "audio".into(), raw_jid: JID.into(), media: Some(json!({ "type": "audio", "mimetype": "audio/ogg", "ptt": true }).to_string()), ..Default::default() };
    let texto = IncomingMessage { id: "EN1".into(), kind: "text".into(), text: "Hello, I need a car tomorrow at the airport please".into(), media: None, ..audio.clone() };
    // Duas em inglês: o idioma da conversa vira inglês e o envio teria o que traduzir.
    ai.store.add_message(&IncomingMessage { id: "EN2".into(), text: "Thanks for the booking, see you tomorrow at the hotel".into(), ..texto.clone() }, false).unwrap();
    ai.store.add_message(&audio, false).unwrap();
    ai.store.add_message(&texto, false).unwrap();
    ai.store.set_setting("deepseek_api_key", Some("ds-key")).unwrap();
    ai.store.set_setting("groq_api_key", Some("gq-key")).unwrap();
    ai.store.set_setting("auto_transcribe", Some("1")).unwrap();
    ai.store.set_locked(JID, true).unwrap();
    let fake = fake(vec![]).await;
    let livre = Arc::get_mut(&mut ai).unwrap();
    livre.deepseek.endpoint = format!("{}/chat/completions", fake.base);
    livre.jev.base_url = Some(fake.base.clone());
    let erros = [
        ai.classify(JID).await.unwrap_err(),
        ai.summarize(JID).await.unwrap_err(),
        ai.draft(JID, "").await.unwrap_err(),
        ai.persona(JID, true).await.unwrap_err(),
        ai.transcribe(JID, "A1").await.unwrap_err(),
        ai.summarize_audio(JID, "A1", false).await.unwrap_err(),
        ai.translate_message(JID, "EN1").await.unwrap_err(),
        ai.translate_outgoing(JID, "Bom dia, tudo certo").await.unwrap_err(),
    ];
    for e in erros {
        assert_eq!(e.to_string(), "Conversa trancada não usa IA.");
    }
    // As automáticas nem disparam, e não deixam erro na conversa.
    let chat = ai.store.get_chat(JID).unwrap().unwrap();
    let tarefas = Arc::strong_count(&ai);
    ai.schedule_classify(JID);
    assert_eq!(Arc::strong_count(&ai), tarefas, "agendou a classificação da trancada");
    assert!(!ai.should_auto_transcribe(&chat));
    ai.auto_transcribe(&chat, &ai.store.get_message(JID, "A1").unwrap().unwrap()).await;
    ai.auto_translate(&chat, &ai.store.get_message(JID, "EN1").unwrap().unwrap(), true).await;
    let chat = ai.store.get_chat(JID).unwrap().unwrap();
    assert!(chat.ai_error.is_none() && chat.ai.is_none());
    assert_eq!(fake.requests().len(), 0);
    assert!(!host.eventos.lock().unwrap().iter().any(|(_, v)| v["chatJid"] == JID && v["text"].is_string()));
    // Destrancada, as mesmas automáticas voltam: o que as segurou foi a tranca.
    ai.store.set_locked(JID, false).unwrap();
    ai.schedule_classify(JID);
    assert_eq!(Arc::strong_count(&ai), tarefas + 1);
    assert!(ai.should_auto_transcribe(&chat));
    ai.shutdown().await;
    std::fs::remove_dir_all(dir).ok();
}
