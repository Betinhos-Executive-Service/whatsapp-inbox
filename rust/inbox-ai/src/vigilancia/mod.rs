//! Vigilância da operação: cruza OS (Dataverse), frota (Infleet) e rota (TomTom/OSRM) e avisa o grupo só em risco.

pub mod config;
pub mod dataverse;
pub mod geo;
pub mod infleet;
pub mod job;
pub mod mensagem;
pub mod regras;
pub mod tipos;

pub use config::{PatchVigilancia, StatusVigilancia, aplicar_patch, criar_vigilancia, ler_config};
pub use job::{ResultadoCiclo, Vigilancia};
