//! Ciclo periódico da vigilância (porte de `server/vigilancia/job.ts`).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use super::dataverse::OsFonte;
use super::geo::{Geocodificar, Rotear};
use super::infleet::{FrotaFonte, normalizar_placa};
use super::mensagem::{Redacao, Redator, SEM_CHAVE, template_reserva};
use super::regras::{avaliar, deve_enviar, marcar_parada};
use super::tipos::*;
use crate::pricing::TokenUsage;

const MIN: i64 = 60_000;
const LIMPAR_APOS_MIN: i64 = 30;
const FALHAS_PARA_AVISAR: u32 = 3;
const REPETIR_AVISO_FONTE_MS: i64 = 60 * MIN;
/// Teto de espera do ciclo em andamento no `parar()`: o `close()` do servidor nunca fica preso.
const PARAR_TIMEOUT_MS: u64 = 10_000;

#[derive(Clone, Debug)]
pub struct ConfigVigilancia {
    pub grupo_jid: String,
    pub janela_min: f64,
    pub cadencia_min: f64,
    pub ensaio: bool,
    pub regras: ConfigRegras,
}

/// Níveis já avisados por OS (o `Store`, em produção).
pub trait EstadoAlertas: Send + Sync {
    fn nivel(&self, os_id: &str) -> Result<Option<String>, String>;
    fn registrar(&self, os_id: &str, nivel: &str, saida_at: i64, at: i64) -> Result<(), String>;
    fn limpar(&self, saida_antes_de: i64) -> Result<i64, String>;
}

impl EstadoAlertas for inbox_core::Store {
    fn nivel(&self, os_id: &str) -> Result<Option<String>, String> {
        self.vigilancia_nivel(os_id).map_err(|e| e.to_string())
    }
    fn registrar(&self, os_id: &str, nivel: &str, saida_at: i64, at: i64) -> Result<(), String> {
        self.vigilancia_registrar(os_id, nivel, saida_at, at).map_err(|e| e.to_string())
    }
    fn limpar(&self, saida_antes_de: i64) -> Result<i64, String> {
        self.vigilancia_limpar(saida_antes_de).map_err(|e| e.to_string())
    }
}

/// Envio ao grupo: `Ok(None)` quando o WhatsApp não está conectado.
#[async_trait]
pub trait Enviador: Send + Sync {
    async fn enviar(&self, jid: &str, texto: &str) -> Result<Option<String>, String>;
    /// WhatsApp conectado agora: sem conexão, o aviso nem chega a chamar a API (que é paga).
    fn conectado(&self) -> bool;
}

/// Envia pelo `WaClient` do `inbox-core`.
pub struct WaEnviador(pub Arc<dyn inbox_core::wa::WaClient>);

#[async_trait]
impl Enviador for WaEnviador {
    async fn enviar(&self, jid: &str, texto: &str) -> Result<Option<String>, String> {
        if !self.conectado() {
            return Ok(None);
        }
        self.0.send(jid, texto, Default::default()).await.map_err(|e| e.to_string())
    }
    fn conectado(&self) -> bool {
        self.0.enabled() && self.0.state().status == inbox_core::wa::ConnectionStatus::Conectado
    }
}

#[async_trait]
pub trait Redige: Send + Sync {
    async fn redigir(&self, av: &Avaliacao) -> Redacao;
}

#[async_trait]
impl Redige for Redator {
    async fn redigir(&self, av: &Avaliacao) -> Redacao {
        Redator::redigir(self, av).await
    }
}

pub type RegistrarUso = Arc<dyn Fn(Option<TokenUsage>, bool) + Send + Sync>;

#[derive(Clone)]
pub struct DepsVigilancia {
    pub dataverse: Arc<dyn OsFonte>,
    pub infleet: Arc<dyn FrotaFonte>,
    pub geocodificador: Arc<dyn Geocodificar>,
    pub roteador: Arc<dyn Rotear>,
    pub redator: Arc<dyn Redige>,
    pub estado: Arc<dyn EstadoAlertas>,
    pub enviador: Arc<dyn Enviador>,
    pub registrar_uso: Option<RegistrarUso>,
    pub log: Arc<dyn Fn(&str) + Send + Sync>,
    pub agora: Arc<dyn Fn() -> i64 + Send + Sync>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Avaliada {
    pub os_id: String,
    pub os: String,
    pub nivel: Nivel,
    pub anterior: Option<Nivel>,
    pub folga_min: Option<i64>,
    pub embarque_localizado: bool,
    pub posicao_conhecida: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Enviada {
    pub os_id: String,
    pub nivel: Nivel,
    pub texto: String,
    pub reserva: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResultadoCiclo {
    pub em: i64,
    pub avaliadas: Vec<Avaliada>,
    pub enviadas: Vec<Enviada>,
    pub erros: Vec<String>,
    pub ensaio: bool,
}

impl ResultadoCiclo {
    /// Mesmo JSON que o servidor TypeScript devolve (camelCase, `null` nos opcionais).
    pub fn to_json(&self) -> Value {
        json!({
            "em": self.em,
            "avaliadas": self.avaliadas.iter().map(|a| json!({
                "osId": a.os_id, "os": a.os, "nivel": a.nivel.as_str(), "anterior": a.anterior.map(Nivel::as_str),
                "folgaMin": a.folga_min, "embarqueLocalizado": a.embarque_localizado, "posicaoConhecida": a.posicao_conhecida,
            })).collect::<Vec<_>>(),
            "enviadas": self.enviadas.iter().map(|e| json!({ "osId": e.os_id, "nivel": e.nivel.as_str(), "texto": e.texto, "reserva": e.reserva })).collect::<Vec<_>>(),
            "erros": self.erros,
            "ensaio": self.ensaio,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Fonte {
    Dataverse,
    Infleet,
    Rota,
}

impl Fonte {
    fn nome(self) -> &'static str {
        match self {
            Self::Dataverse => "Dataverse",
            Self::Infleet => "Infleet",
            Self::Rota => "rota",
        }
    }
}

#[derive(Default)]
struct Memoria {
    paradas: HashMap<String, Parada>,
    falhas: HashMap<Fonte, u32>,
    avisado_at: HashMap<Fonte, i64>,
    /// OS cujo embarque não foi localizado já registradas no log (uma vez por processo).
    nao_localizado_logado: HashSet<String>,
}

type Espera = watch::Receiver<Option<Result<ResultadoCiclo, String>>>;

pub struct Vigilancia {
    deps: DepsVigilancia,
    config: ConfigVigilancia,
    memoria: Mutex<Memoria>,
    timer: Mutex<Option<JoinHandle<()>>>,
    rodando: Mutex<Option<Espera>>,
    ultimo: Mutex<Option<ResultadoCiclo>>,
}

impl Vigilancia {
    pub fn new(deps: DepsVigilancia, config: ConfigVigilancia) -> Arc<Self> {
        Arc::new(Self { deps, config, memoria: Mutex::new(Memoria::default()), timer: Mutex::new(None), rodando: Mutex::new(None), ultimo: Mutex::new(None) })
    }

    pub fn ultimo(&self) -> Option<ResultadoCiclo> {
        self.ultimo.lock().unwrap().clone()
    }

    pub fn em_execucao(&self) -> bool {
        self.timer.lock().unwrap().is_some()
    }

    fn agora(&self) -> i64 {
        (self.deps.agora)()
    }

    fn log(&self, m: &str) {
        (self.deps.log)(m)
    }

    /// Liga o timer (primeiro ciclo já, depois a cada `cadencia_min`); precisa de runtime tokio.
    pub fn iniciar(self: &Arc<Self>) {
        let mut timer = self.timer.lock().unwrap();
        if timer.is_some() {
            return;
        }
        let this = self.clone();
        let cadencia = Duration::from_millis((self.config.cadencia_min * MIN as f64) as u64);
        *timer = Some(tokio::spawn(async move {
            // O ciclo roda em tarefa própria: um ciclo lento não atrasa o relógio (como o `setInterval` do Node).
            let mut ticks = tokio::time::interval_at(tokio::time::Instant::now(), cadencia);
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                ticks.tick().await;
                let t = this.clone();
                tokio::spawn(async move {
                    if let Err(e) = t.ciclo().await {
                        t.log(&format!("Vigilância: ciclo falhou: {e}"));
                    }
                });
            }
        }));
    }

    /// Cancela o timer e espera o ciclo em andamento (se houver) por no máximo 10 s.
    pub async fn parar(&self) {
        if let Some(h) = self.timer.lock().unwrap().take() {
            h.abort();
        }
        let Some(mut rx) = self.rodando.lock().unwrap().clone() else { return };
        let fim = async { while rx.borrow().is_none() && rx.changed().await.is_ok() {} };
        if tokio::time::timeout(Duration::from_millis(PARAR_TIMEOUT_MS), fim).await.is_err() {
            self.log(&format!("Vigilância: parada sem esperar o ciclo em andamento (passou de {} s).", PARAR_TIMEOUT_MS / 1000));
        }
    }

    /// Um ciclo por vez: chamada concorrente recebe o ciclo em andamento.
    pub async fn ciclo(self: &Arc<Self>) -> Result<ResultadoCiclo, String> {
        let mut rx = {
            let mut rodando = self.rodando.lock().unwrap();
            match rodando.as_ref() {
                Some(rx) => rx.clone(),
                None => {
                    let (tx, rx) = watch::channel(None);
                    *rodando = Some(rx.clone());
                    let this = self.clone();
                    tokio::spawn(async move {
                        let r = this.executar().await;
                        *this.rodando.lock().unwrap() = None;
                        let _ = tx.send(Some(r));
                    });
                    rx
                }
            }
        };
        loop {
            if let Some(r) = rx.borrow().clone() {
                return r;
            }
            if rx.changed().await.is_err() {
                return rx.borrow().clone().unwrap_or_else(|| Err("ciclo interrompido".into()));
            }
        }
    }

    async fn executar(&self) -> Result<ResultadoCiclo, String> {
        let agora = self.agora();
        let mut r = ResultadoCiclo { em: agora, avaliadas: vec![], enviadas: vec![], erros: vec![], ensaio: self.config.ensaio };
        self.deps.estado.limpar(agora - LIMPAR_APOS_MIN * MIN)?;

        let lista = {
            let busca = self.deps.dataverse.os_na_janela(agora, self.config.janela_min).await;
            self.fonte(Fonte::Dataverse, busca, &mut r).await
        };
        let frota = {
            let busca = self.deps.infleet.frota().await;
            self.fonte(Fonte::Infleet, busca, &mut r).await
        };
        let (Some(lista), Some(frota)) = (lista, frota) else { return Ok(self.concluir(r)) };

        let (mut rotas_pedidas, mut rotas_falhas) = (0u32, 0u32);
        for os in &lista {
            let rotulo = os.numero.clone().unwrap_or_else(|| os.id.clone());
            if let Err(e) = self.processar(os, &frota, agora, &mut r, &mut rotas_pedidas, &mut rotas_falhas).await {
                r.erros.push(format!("{rotulo}: {e}"));
            }
        }
        // A fonte "rota" só conta como fora quando todas as rotas pedidas no ciclo falharam.
        if rotas_pedidas > 0 {
            self.contar_fonte(Fonte::Rota, rotas_falhas == rotas_pedidas, &mut r).await;
        }
        Ok(self.concluir(r))
    }

    async fn processar(&self, os: &OsVigiada, frota: &HashMap<String, Posicao>, agora: i64, r: &mut ResultadoCiclo, pedidas: &mut u32, falhas: &mut u32) -> Result<(), String> {
        let rotulo = os.numero.clone().unwrap_or_else(|| os.id.clone());
        let chave_placa = os.placa.as_deref().filter(|p| !p.is_empty()).map(|p| normalizar_placa(Some(p)));
        let posicao = chave_placa.as_ref().and_then(|c| frota.get(c));
        let parada = match (posicao, &chave_placa) {
            (Some(p), Some(c)) => {
                let mut m = self.memoria.lock().unwrap();
                let nova = marcar_parada(m.paradas.get(c).copied(), p);
                m.paradas.insert(c.clone(), nova);
                Some(nova)
            }
            _ => None,
        };
        let mut embarque: Option<Coord> = None;
        if let Some(endereco) = os.endereco.as_deref().filter(|e| !e.is_empty()) {
            match self.deps.geocodificador.localizar(endereco).await {
                Ok(c) => {
                    embarque = c;
                    if c.is_none() && self.memoria.lock().unwrap().nao_localizado_logado.insert(os.id.clone()) {
                        self.log(&format!("Vigilância: {rotulo}: embarque não localizável."));
                    }
                }
                Err(e) => r.erros.push(format!("Geocodificação da {rotulo}: {e}")),
            }
        }
        let mut rota = None;
        if let (Some(p), Some(emb)) = (posicao, embarque)
            && ((os.saida_at - agora) as f64) <= self.config.regras.rota_ate_min * MIN as f64
        {
            *pedidas += 1;
            rota = self.deps.roteador.rota(Coord { lat: p.lat, lon: p.lon }, emb).await;
            if rota.is_none() {
                *falhas += 1;
                r.erros.push(format!("{rotulo}: rota indisponível"));
            }
        }
        let av = avaliar(&EntradaAvaliacao { os, posicao, rota, embarque, parada, agora, cfg: self.config.regras });
        let anterior = self.deps.estado.nivel(&os.id)?.and_then(|n| Nivel::parse(&n));
        r.avaliadas.push(Avaliada {
            os_id: os.id.clone(),
            os: av.fatos.os.clone(),
            nivel: av.nivel,
            anterior,
            folga_min: av.fatos.folga_min,
            embarque_localizado: embarque.is_some(),
            posicao_conhecida: posicao.is_some(),
        });
        if deve_enviar(anterior, av.nivel) {
            self.avisar(&av, os, r).await?;
        }
        Ok(())
    }

    async fn avisar(&self, av: &Avaliacao, os: &OsVigiada, r: &mut ResultadoCiclo) -> Result<(), String> {
        if self.config.ensaio {
            r.enviadas.push(Enviada { os_id: os.id.clone(), nivel: av.nivel, texto: template_reserva(av), reserva: true });
            return Ok(());
        }
        let desconectado = format!("WhatsApp desconectado: aviso da {} fica para o próximo ciclo.", av.fatos.os);
        if !self.deps.enviador.conectado() {
            r.erros.push(desconectado);
            return Ok(());
        }
        let red = self.deps.redator.redigir(av).await;
        // Sem chave da API nada foi chamado: não conta como uso nem como falha.
        if !(red.usage.is_none() && red.reserva && red.erro.as_deref() == Some(SEM_CHAVE))
            && let Some(registrar) = &self.deps.registrar_uso
        {
            registrar(red.usage, !red.reserva);
        }
        if let Some(erro) = &red.erro {
            self.log(&format!("Vigilância: redação pela API falhou ({erro}); usando o template."));
        }
        if self.deps.enviador.enviar(&self.config.grupo_jid, &red.texto).await?.is_none() {
            r.erros.push(desconectado);
            return Ok(());
        }
        self.deps.estado.registrar(&os.id, av.nivel.as_str(), os.saida_at, self.agora())?;
        r.enviadas.push(Enviada { os_id: os.id.clone(), nivel: av.nivel, texto: red.texto, reserva: red.reserva });
        Ok(())
    }

    async fn fonte<T>(&self, nome: Fonte, busca: Result<T, String>, r: &mut ResultadoCiclo) -> Option<T> {
        match busca {
            Ok(v) => {
                self.contar_fonte(nome, false, r).await;
                Some(v)
            }
            Err(e) => {
                r.erros.push(format!("{}: {e}", nome.nome()));
                self.contar_fonte(nome, true, r).await;
                None
            }
        }
    }

    /// 3 falhas seguidas: aviso no grupo (1 por hora); ao voltar, avisa que normalizou.
    async fn contar_fonte(&self, nome: Fonte, falhou: bool, r: &mut ResultadoCiclo) {
        let (n, avisado_at) = {
            let mut m = self.memoria.lock().unwrap();
            let n = if falhou { m.falhas.get(&nome).copied().unwrap_or(0) + 1 } else { 0 };
            m.falhas.insert(nome, n);
            (n, m.avisado_at.get(&nome).copied())
        };
        if falhou && n >= FALHAS_PARA_AVISAR && avisado_at.is_none_or(|a| self.agora() - a >= REPETIR_AVISO_FONTE_MS) {
            let texto = format!("*⚠️ Vigilância sem dados: {}*\n• {n} ciclos seguidos sem resposta. Os avisos de atraso podem não sair até normalizar.", nome.nome());
            if self.enviar_servico(&texto, r).await {
                self.memoria.lock().unwrap().avisado_at.insert(nome, self.agora());
            }
        } else if !falhou && avisado_at.is_some() {
            let texto = format!("*✅ Vigilância normalizada: {}*\n• Voltou a responder; os avisos seguem normalmente.", nome.nome());
            if self.enviar_servico(&texto, r).await {
                self.memoria.lock().unwrap().avisado_at.remove(&nome);
            }
        }
    }

    async fn enviar_servico(&self, texto: &str, r: &mut ResultadoCiclo) -> bool {
        if self.config.ensaio {
            r.enviadas.push(Enviada { os_id: String::new(), nivel: Nivel::Ok, texto: texto.to_string(), reserva: true });
            return true;
        }
        match self.deps.enviador.enviar(&self.config.grupo_jid, texto).await {
            Ok(id) => id.is_some(),
            Err(e) => {
                r.erros.push(format!("Aviso de serviço não enviado: {e}"));
                false
            }
        }
    }

    fn concluir(&self, r: ResultadoCiclo) -> ResultadoCiclo {
        for e in &r.erros {
            self.log(&format!("Vigilância: {e}"));
        }
        *self.ultimo.lock().unwrap() = Some(r.clone());
        r
    }
}
