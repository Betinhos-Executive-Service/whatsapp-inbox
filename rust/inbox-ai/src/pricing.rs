//! Preço estimado de cada chamada de IA (porte de `server/pricing.ts`). É estimativa: a fatura real vem de cada provedor.

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Jev,
    Deepseek,
    Local,
    Claude,
}

impl Provider {
    pub fn as_str(self) -> &'static str {
        match self {
            Provider::Jev => "jev",
            Provider::Deepseek => "deepseek",
            Provider::Local => "local",
            Provider::Claude => "claude",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageKind {
    Classificar,
    Rascunho,
    Resumo,
    Vigilancia,
    Traduzir,
}

impl UsageKind {
    pub fn as_str(self) -> &'static str {
        match self {
            UsageKind::Classificar => "classificar",
            UsageKind::Rascunho => "rascunho",
            UsageKind::Resumo => "resumo",
            UsageKind::Vigilancia => "vigilancia",
            UsageKind::Traduzir => "traduzir",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TokenUsage {
    pub input_tokens: i64,
    pub output_tokens: i64,
    /// Parte da entrada que veio do cache do provedor (a DeepSeek cobra 50x menos por ela).
    pub cached_tokens: i64,
}

impl From<TokenUsage> for inbox_core::inputs::TokenUsage {
    fn from(u: TokenUsage) -> Self {
        Self { input_tokens: u.input_tokens, output_tokens: u.output_tokens, cached_tokens: u.cached_tokens }
    }
}

/// US$ por milhão de tokens.
#[derive(Clone, Copy, Debug)]
pub struct Rate {
    pub input: f64,
    pub cached: f64,
    pub output: f64,
}

const fn rate(input: f64, cached: f64, output: f64) -> Rate {
    Rate { input, cached, output }
}

/// Tabela pública consultada em 07/10/2026. Jev: entrada US$ 0,042/M, saída gratuita.
pub const RATE_JEV: Rate = rate(0.042, 0.042, 0.0);
/// DeepSeek deepseek-v4-pro (padrão), fora de pico.
pub const RATE_DEEPSEEK: Rate = rate(0.66, 0.022, 1.98);
pub const RATE_ZERO: Rate = rate(0.0, 0.0, 0.0);

fn deepseek_rate(model: &str) -> Option<Rate> {
    match model {
        "deepseek-v4-pro" => Some(RATE_DEEPSEEK),
        "deepseek-flash" => Some(rate(0.15, 0.003, 0.6)),
        _ => None,
    }
}

/// Claude pela API da Anthropic (cobrado por token), em ordem de declaração.
const CLAUDE_API_RATES: [(&str, Rate); 4] = [
    ("claude-fable-5-1", rate(10.0, 0.25, 50.0)),
    ("claude-opus-5-5", rate(4.0, 0.2, 20.0)),
    ("claude-sonnet-5-5", rate(2.0, 0.2, 10.0)),
    ("claude-haiku-5-5", rate(0.1, 0.01, 0.5)),
];

fn claude_rate(model: &str) -> Option<Rate> {
    CLAUDE_API_RATES.iter().find(|(k, _)| *k == model).map(|(_, r)| *r)
}

/// Quanto custaria pela API uma chamada feita pelo plano (modelo gravado como `claude-<alias>`).
pub fn claude_plan_equivalent_usd(model: Option<&str>, usage: TokenUsage) -> f64 {
    let alias = model.unwrap_or("").strip_prefix("claude-").unwrap_or(model.unwrap_or(""));
    let prefix = format!("claude-{alias}-");
    let id = CLAUDE_API_RATES.iter().map(|(k, _)| *k).find(|k| k.starts_with(&prefix)).unwrap_or("claude-sonnet-5-5");
    estimate_cost_usd(Provider::Claude, usage, crate::js::now_ms(), Some(id))
}

/// Horário de pico da DeepSeek: segunda a sexta, 01:00-04:00 e 06:00-10:00 UTC.
pub fn is_deepseek_peak(at_ms: i64) -> bool {
    let days = at_ms.div_euclid(86_400_000);
    let day = (days + 4).rem_euclid(7);
    if day == 0 || day == 6 {
        return false;
    }
    let h = at_ms.rem_euclid(86_400_000) / 3_600_000;
    (1..4).contains(&h) || (6..10).contains(&h)
}

pub fn estimate_cost_usd(provider: Provider, usage: TokenUsage, at_ms: i64, model: Option<&str>) -> f64 {
    let model = model.filter(|m| !m.is_empty());
    let r = match (provider, model) {
        (Provider::Deepseek, Some(m)) => deepseek_rate(m).unwrap_or(RATE_DEEPSEEK),
        (Provider::Claude, Some(m)) => claude_rate(m).unwrap_or(RATE_ZERO),
        (Provider::Deepseek, None) => RATE_DEEPSEEK,
        (Provider::Jev, _) => RATE_JEV,
        _ => RATE_ZERO,
    };
    let fresh = (usage.input_tokens - usage.cached_tokens).max(0) as f64;
    let usd = (fresh * r.input + usage.cached_tokens as f64 * r.cached + usage.output_tokens as f64 * r.output) / 1_000_000.0;
    if provider == Provider::Deepseek && is_deepseek_peak(at_ms) { usd * 2.0 } else { usd }
}

/// Cotação padrão US$->R$ quando a pessoa ainda não ajustou a sua em Configurações.
pub const DEFAULT_USD_BRL: f64 = 5.5;
