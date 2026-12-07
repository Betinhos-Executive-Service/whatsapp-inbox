//! IA e vigilância do WhatsApp Inbox: porte de `server/ai.ts`, `jev.ts`, `deepseek.ts`, `claude.ts`, `groq.ts`,
//! `agent.ts`, `pricing.ts` e `server/vigilancia/*`. A fachada para o servidor é `service::Ai`.

pub mod agent;
pub mod claude;
pub mod deepseek;
pub mod groq;
pub mod http;
pub mod jev;
pub mod js;
pub mod pricing;
pub mod prompts;
pub mod service;
pub mod vigilancia;

pub use service::{Ai, AiHost, AiPrefs, AgentJob};
