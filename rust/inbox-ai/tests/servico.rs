//! Fachada `Ai` com um `Store` real em arquivo temporário e servidores falsos (nenhuma chamada externa),
//! e o ciclo da vigilância com fontes falsas.

mod comum;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use comum::*;
use inbox_ai::pricing::TokenUsage;
use inbox_ai::service::{Ai, AiHost, AiPrefs};
use inbox_ai::vigilancia::dataverse::OsFonte;
use inbox_ai::vigilancia::geo::{Geocodificar, Rotear};
use inbox_ai::vigilancia::infleet::FrotaFonte;
use inbox_ai::vigilancia::job::{ConfigVigilancia, DepsVigilancia, Enviador, EstadoAlertas, Redige, RegistrarUso, Vigilancia};
use inbox_ai::vigilancia::mensagem::Redacao;
use inbox_ai::vigilancia::tipos::{Avaliacao, CONFIG_REGRAS_PADRAO, Coord, Nivel, OsVigiada, Posicao, Rota};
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
    async fn ensure_mcp(&self, _bin: &std::path::Path) -> anyhow::Result<()> {
        Ok(())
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

const LIGADO: AiPrefs = AiPrefs { use_ai_classify: true, use_claude_agent: true, use_persona: true };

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

// ---- vigilância: ciclo com fontes falsas

struct Os(Vec<OsVigiada>);
#[async_trait]
impl OsFonte for Os {
    async fn os_na_janela(&self, _agora: i64, _janela: f64) -> Result<Vec<OsVigiada>, String> {
        Ok(self.0.clone())
    }
}
struct Frota(HashMap<String, Posicao>);
#[async_trait]
impl FrotaFonte for Frota {
    async fn frota(&self) -> Result<HashMap<String, Posicao>, String> {
        Ok(self.0.clone())
    }
}
struct Geo;
#[async_trait]
impl Geocodificar for Geo {
    async fn localizar(&self, _e: &str) -> Result<Option<Coord>, String> {
        Ok(Some(Coord { lat: -23.5505, lon: -46.6333 }))
    }
}
struct Rota70;
#[async_trait]
impl Rotear for Rota70 {
    async fn rota(&self, _o: Coord, _d: Coord) -> Option<Rota> {
        Some(Rota { minutos: 70, km: 40.0, sem_transito: false })
    }
}
struct Texto;
#[async_trait]
impl Redige for Texto {
    async fn redigir(&self, av: &Avaliacao) -> Redacao {
        Redacao { texto: format!("aviso {} {}", av.fatos.os, av.nivel.as_str()), usage: Some(TokenUsage { input_tokens: 10, output_tokens: 5, cached_tokens: 0 }), reserva: false, erro: None }
    }
}
#[derive(Default)]
struct Memoria(Mutex<HashMap<String, String>>);
impl EstadoAlertas for Memoria {
    fn nivel(&self, os_id: &str) -> Result<Option<String>, String> {
        Ok(self.0.lock().unwrap().get(os_id).cloned())
    }
    fn registrar(&self, os_id: &str, nivel: &str, _s: i64, _a: i64) -> Result<(), String> {
        self.0.lock().unwrap().insert(os_id.into(), nivel.into());
        Ok(())
    }
    fn limpar(&self, _antes: i64) -> Result<i64, String> {
        Ok(0)
    }
}
#[derive(Default)]
struct Saida(Mutex<Vec<(String, String)>>);
#[async_trait]
impl Enviador for Saida {
    async fn enviar(&self, jid: &str, texto: &str) -> Result<Option<String>, String> {
        self.0.lock().unwrap().push((jid.into(), texto.into()));
        Ok(Some("id".into()))
    }
    fn conectado(&self) -> bool {
        true
    }
}

fn vigilancia(ensaio: bool, saida: Arc<Saida>, usos: Arc<Mutex<Vec<(Option<TokenUsage>, bool)>>>) -> Arc<Vigilancia> {
    let agora = 1_800_000_000_000i64;
    let os = OsVigiada { id: "os1".into(), numero: Some("OS-1".into()), saida_at: agora + 20 * 60_000, endereco: Some("Hotel Unique".into()), cliente: Some("Ana".into()), passageiros: None, motorista: Some("João".into()), placa: Some("ABC1D23".into()) };
    let pos = Posicao { placa: "ABC1D23".into(), lat: -23.4356, lon: -46.4731, endereco: Some("Guarulhos".into()), velocidade_kmh: 50.0, ignicao: true, fix_at: agora - 60_000, motorista: None };
    let registrar: RegistrarUso = Arc::new(move |u, ok| usos.lock().unwrap().push((u, ok)));
    let deps = DepsVigilancia {
        dataverse: Arc::new(Os(vec![os])),
        infleet: Arc::new(Frota(HashMap::from([("ABC1D23".to_string(), pos)]))),
        geocodificador: Arc::new(Geo),
        roteador: Arc::new(Rota70),
        redator: Arc::new(Texto),
        estado: Arc::new(Memoria::default()),
        enviador: saida,
        registrar_uso: Some(registrar),
        log: Arc::new(|_| {}),
        agora: Arc::new(move || agora),
    };
    Vigilancia::new(deps, ConfigVigilancia { grupo_jid: "grupo@g.us".into(), janela_min: 120.0, cadencia_min: 5.0, ensaio, regras: CONFIG_REGRAS_PADRAO })
}

#[tokio::test]
async fn ciclo_avisa_atraso_uma_vez_e_conta_o_uso() {
    let saida = Arc::new(Saida::default());
    let usos = Arc::new(Mutex::new(vec![]));
    let v = vigilancia(false, saida.clone(), usos.clone());
    let r = v.ciclo().await.unwrap();
    assert_eq!(r.avaliadas.len(), 1);
    assert_eq!(r.avaliadas[0].nivel, Nivel::Atraso);
    assert!(r.avaliadas[0].embarque_localizado && r.avaliadas[0].posicao_conhecida);
    assert_eq!(r.enviadas.len(), 1);
    assert_eq!(saida.0.lock().unwrap()[0], ("grupo@g.us".to_string(), "aviso OS-1 atraso".to_string()));
    assert_eq!(usos.lock().unwrap().len(), 1);
    // Mesmo nível no ciclo seguinte: não repete o aviso.
    let r2 = v.ciclo().await.unwrap();
    assert!(r2.enviadas.is_empty());
    assert_eq!(saida.0.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn ciclo_em_ensaio_nao_envia() {
    let saida = Arc::new(Saida::default());
    let usos = Arc::new(Mutex::new(vec![]));
    let v = vigilancia(true, saida.clone(), usos);
    let r = v.ciclo().await.unwrap();
    assert!(r.ensaio);
    assert_eq!(r.avaliadas.len(), 1);
    assert!(saida.0.lock().unwrap().is_empty(), "ensaio nunca envia ao grupo");
}
