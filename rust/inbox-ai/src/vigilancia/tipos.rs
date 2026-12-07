//! Tipos da vigilância de OS (porte de `server/vigilancia/tipos.ts`).

pub use inbox_core::inputs::Coord;

#[derive(Clone, Debug, PartialEq)]
pub struct OsVigiada {
    pub id: String,
    /// `cr40f_id`, ex.: "OS-1234".
    pub numero: Option<String>,
    /// Horário de saída (epoch ms).
    pub saida_at: i64,
    /// Endereço de embarque já extraído da primeira linha de `cr40f_endereodesada`.
    pub endereco: Option<String>,
    pub cliente: Option<String>,
    pub passageiros: Option<String>,
    pub motorista: Option<String>,
    pub placa: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Posicao {
    pub placa: String,
    pub lat: f64,
    pub lon: f64,
    pub endereco: Option<String>,
    pub velocidade_kmh: f64,
    pub ignicao: bool,
    /// Última atualização da Infleet (epoch ms).
    pub fix_at: i64,
    pub motorista: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rota {
    pub minutos: i64,
    pub km: f64,
    pub sem_transito: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Nivel {
    Ok,
    SemProgramacao,
    SemSinal,
    Parado,
    Atraso,
    Atencao,
}

impl Nivel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::SemProgramacao => "sem_programacao",
            Self::SemSinal => "sem_sinal",
            Self::Parado => "parado",
            Self::Atraso => "atraso",
            Self::Atencao => "atencao",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "ok" => Self::Ok,
            "sem_programacao" => Self::SemProgramacao,
            "sem_sinal" => Self::SemSinal,
            "parado" => Self::Parado,
            "atraso" => Self::Atraso,
            "atencao" => Self::Atencao,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConfigRegras {
    pub margem_min: f64,
    pub rota_ate_min: f64,
    pub parado_ate_min: f64,
    pub parado_dist_km: f64,
    pub parado_min: f64,
    pub sem_sinal_min: f64,
}

pub const CONFIG_REGRAS_PADRAO: ConfigRegras =
    ConfigRegras { margem_min: 10.0, rota_ate_min: 60.0, parado_ate_min: 30.0, parado_dist_km: 1.0, parado_min: 10.0, sem_sinal_min: 10.0 };

#[derive(Clone, Debug, PartialEq)]
pub struct PosicaoFato {
    pub endereco: Option<String>,
    pub minutos_sem_atualizar: i64,
    pub velocidade_kmh: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fatos {
    pub os: String,
    pub cliente: Option<String>,
    pub passageiros: Option<String>,
    pub motorista: Option<String>,
    pub placa: Option<String>,
    pub embarque: Option<String>,
    pub saida_at: i64,
    pub faltam_min: i64,
    pub posicao: Option<PosicaoFato>,
    pub distancia_km: Option<f64>,
    pub trajeto_min: Option<i64>,
    pub chegada_at: Option<i64>,
    /// Positivo = chega antes do horário; negativo = atraso.
    pub folga_min: Option<i64>,
    pub sem_transito: bool,
    pub parado_ha_min: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Avaliacao {
    pub os_id: String,
    pub nivel: Nivel,
    pub fatos: Fatos,
}

/// Desde quando o carro está parado no mesmo ponto (memória do job entre ciclos).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parada {
    pub lat: f64,
    pub lon: f64,
    pub desde_at: i64,
}

pub struct EntradaAvaliacao<'a> {
    pub os: &'a OsVigiada,
    pub posicao: Option<&'a Posicao>,
    pub rota: Option<Rota>,
    pub embarque: Option<Coord>,
    pub parada: Option<Parada>,
    pub agora: i64,
    pub cfg: ConfigRegras,
}
