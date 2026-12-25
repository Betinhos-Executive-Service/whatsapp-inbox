//! Quanto a própria câmera manda, conforme a rede: desce na hora com perda ou descarte, sobe devagar com o caminho
//! limpo. Estado puro, guiado pelos avisos da biblioteca; a captura lê `setting` entre quadros.
//!
//! Versão enxuta do controle de banda do Zeus (`RateControl`, `src/video_rate.rs`), Copyright (c) 2026 Carmine
//! Paolino, licença MIT: texto completo em `THIRD-PARTY-NOTICES.md`, na raiz do repositório. Ficaram de fora o tempo
//! de ida e volta, a estimativa do outro lado (REMB), a medida do que ele recebe e segurar a subida quando ele pede
//! quadro-chave.

use std::time::{Duration, Instant};

use whatsapp_rust::voip::{CallEvent, VideoFecConfig};

/// Um tamanho de imagem e o máximo que vale gastar nele; acima disso rende mais uma imagem maior.
struct Tier {
    /// Lados maior e menor, em qualquer orientação.
    max_size: (usize, usize),
    max_bitrate: u32,
}

/// Todos a 15 imagens por segundo: a fluidez não cai com a rede, só o tamanho. O teto é 960×540 e não
/// 1280×720 porque o codificador é por software e a imagem maior custa quase o dobro de CPU (`ensaio-video.md` §2).
/// O lado menor também tem limite: câmera 4:3 sai a 720×540, e não a 960×720.
const TIERS: [Tier; 3] = [Tier { max_size: (320, 240), max_bitrate: 250_000 }, Tier { max_size: (640, 480), max_bitrate: 700_000 }, Tier { max_size: (960, 540), max_bitrate: 1_200_000 }];
/// Abaixo disto o degrau `n + 1` desce para `n`. Menor que o máximo de `n`, onde se sobe: taxa parada na divisa não
/// troca de tamanho a toda hora.
const STEP_DOWN: [u32; 2] = [200_000, 550_000];
const FLOOR: u32 = 120_000;
/// Cabe num 4G fraco junto com o áudio.
const START: u32 = 500_000;
const START_TIER: usize = 1;

/// Fração perdida acima da qual a taxa cai. Entre as duas, comum em rede sem fio saudável, a
/// taxa fica; abaixo de `START` ainda sobe, sondando, senão uma perda pequena e constante a prenderia no piso.
const LOSS_CONGESTED: f64 = 0.10;
const LOSS_CLEAN: f64 = 0.02;
const DROP_CUT: f64 = 0.7;
/// Um aperto só rende vários avisos (depois de um descarte vem um por imagem até o quadro-chave) e vale um corte.
const CUT_EVERY: Duration = Duration::from_millis(800);
/// Sem subir depois de um sinal de aperto.
const CALM: Duration = Duration::from_secs(3);
const RISE: f64 = 1.08;
const RISE_EVERY: Duration = Duration::from_secs(1);
/// Perto da taxa que já deu errado, e dela em diante, só sondando.
const PROBE_RISE: f64 = 1.02;
const LIMIT: f64 = 0.9;
/// Quanto a taxa se mantém no máximo do degrau antes de a imagem crescer. Dobra quando o aperto vem logo depois, e
/// volta quando a imagem maior passou da provação.
const STEP_UP_HOLD: Duration = Duration::from_secs(4);
const STEP_UP_HOLD_MAX: Duration = Duration::from_secs(64);
const STEP_UP_PROBATION: Duration = Duration::from_secs(10);

/// O que a captura aplica ao próximo quadro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setting {
    /// Lados maior e menor da imagem enviada.
    pub max_size: (usize, usize),
    /// Taxa do codificador, em bit/s, já sem a parte da correção de erro.
    pub bitrate: u32,
}

/// O controle de uma câmera ligada; câmera nova começa outro.
#[derive(Debug)]
pub struct RateControl {
    /// O que vai na rede, correção de erro incluída.
    bitrate: u32,
    tier: usize,
    /// Última fração perdida relatada, em 1/256.
    lost: u8,
    /// O áudio desta chamada nos relatórios, aprendido dos que só falam dele.
    audio_ssrc: Option<u32>,
    /// O vídeo, do mesmo jeito.
    video_ssrc: Option<u32>,
    congested_at: Option<Instant>,
    cut_at: Option<Instant>,
    raised_at: Option<Instant>,
    /// Um pouco abaixo da taxa em que o último aperto começou.
    limit: Option<u32>,
    at_top_since: Option<Instant>,
    stepped_up_at: Option<Instant>,
    step_up_hold: Duration,
}

impl Default for RateControl {
    fn default() -> Self {
        Self {
            bitrate: START,
            tier: START_TIER,
            lost: 0,
            audio_ssrc: None,
            video_ssrc: None,
            congested_at: None,
            cut_at: None,
            raised_at: None,
            limit: None,
            at_top_since: None,
            stepped_up_at: None,
            step_up_hold: STEP_UP_HOLD,
        }
    }
}

impl RateControl {
    pub fn setting(&self) -> Setting {
        Setting { max_size: TIERS[self.tier].max_size, bitrate: scale(self.bitrate, video_share(VideoFecConfig::default(), self.lost)) }
    }

    /// Um aviso da biblioteca; os que não falam da rede não mudam nada.
    pub fn on_event(&mut self, ev: &CallEvent, now: Instant) {
        match ev {
            CallEvent::RtcpReceived { reports_audio, reports_video, report_blocks, .. } => {
                // A biblioteca não diz de quem é cada bloco: só o relatório de uma mídia só, com um bloco, ensina.
                match (reports_audio, reports_video, &report_blocks[..]) {
                    (true, false, [b]) => self.audio_ssrc = Some(b.ssrc),
                    (false, true, [b]) => self.video_ssrc = Some(b.ssrc),
                    _ => {}
                }
                if !reports_video {
                    return;
                }
                // Sem saber qual é o do vídeo, vale o pior dos que não são sabidamente do áudio.
                let ours = |ssrc| self.video_ssrc.map_or(Some(ssrc) != self.audio_ssrc, |video| video == ssrc);
                if let Some(lost) = report_blocks.iter().filter(|b| ours(b.ssrc)).map(|b| b.fraction_lost).max() {
                    self.on_loss(lost, now);
                }
            }
            CallEvent::OutboundMediaDropped { video_access_units: 1.., .. } => self.cut(DROP_CUT, now),
            _ => {}
        }
    }

    fn on_loss(&mut self, lost: u8, now: Instant) {
        self.lost = lost;
        let loss = f64::from(lost) / 256.0;
        if loss > LOSS_CONGESTED {
            self.cut(1.0 - loss / 2.0, now);
        } else if loss < LOSS_CLEAN {
            self.rise(RISE, u32::MAX, now);
        } else if self.bitrate < START {
            self.rise(PROBE_RISE, START, now);
        } else {
            self.congested_at = Some(now);
            self.at_top_since = None;
        }
    }

    fn cut(&mut self, factor: f64, now: Instant) {
        self.congested_at = Some(now);
        self.at_top_since = None;
        if !passed(self.cut_at, CUT_EVERY, now) {
            return;
        }
        let first = passed(self.cut_at, CALM, now);
        self.cut_at = Some(now);
        // Cortes seguidos são o mesmo aperto: o limite é onde ele começou, senão a volta seria toda sondando.
        if first {
            self.limit = Some(scale(self.bitrate, LIMIT));
        }
        if let Some(at) = self.stepped_up_at.take() {
            let failed = now.duration_since(at) < STEP_UP_PROBATION;
            self.step_up_hold = if failed { (self.step_up_hold * 2).min(STEP_UP_HOLD_MAX) } else { STEP_UP_HOLD };
        }
        self.bitrate = scale(self.bitrate, factor).max(FLOOR);
        while self.tier > 0 && self.bitrate < STEP_DOWN[self.tier - 1] {
            self.tier -= 1;
        }
    }

    /// Sobe por `factor`, sem passar de `top`.
    fn rise(&mut self, factor: f64, top: u32, now: Instant) {
        if !passed(self.congested_at, CALM, now) || !passed(self.raised_at, RISE_EVERY, now) {
            return;
        }
        self.raised_at = Some(now);
        let (fast, probe) = (scale(self.bitrate, factor), scale(self.bitrate, PROBE_RISE));
        self.bitrate = self.limit.map_or(fast, |limit| fast.min(limit.max(probe))).min(top);
        if self.bitrate >= TIERS[self.tier].max_bitrate && self.tier + 1 < TIERS.len() {
            let since = *self.at_top_since.get_or_insert(now);
            if now.duration_since(since) >= self.step_up_hold {
                self.tier += 1;
                self.at_top_since = None;
                self.stepped_up_at = Some(now);
            }
        }
        self.bitrate = self.bitrate.min(TIERS[self.tier].max_bitrate);
    }
}

/// `at` nunca aconteceu ou já faz `wait`.
fn passed(at: Option<Instant>, wait: Duration, now: Instant) -> bool {
    at.is_none_or(|at| now.duration_since(at) >= wait)
}

/// A parte do vídeo no que vai na rede: a biblioteca manda um pacote de correção a cada grupo de pacotes de vídeo,
/// e o grupo encolhe com perda. Conta em pacotes: em bytes a correção pesa um pouco mais em quadros pequenos.
fn video_share(fec: VideoFecConfig, lost: u8) -> f64 {
    if !fec.enabled {
        return 1.0;
    }
    let group = f64::from(if lost > fec.loss_threshold { fec.lossy_group } else { fec.clean_group }.clamp(2, 8));
    group / (group + 1.0)
}

fn scale(bitrate: u32, factor: f64) -> u32 {
    (f64::from(bitrate) * factor).round() as u32
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use whatsapp_rust::voip_control::MediaRtcpReportBlock;

    const AUDIO: u32 = 7;
    const VIDEO: u32 = 9;

    fn rtcp(reports_audio: bool, reports_video: bool, blocks: &[(u32, u8)]) -> CallEvent {
        let block = |&(ssrc, lost): &(u32, u8)| {
            MediaRtcpReportBlock::builder().ssrc(ssrc).fraction_lost(lost).cumulative_lost(0).extended_highest_sequence(0).jitter(0).last_sender_report(0).delay_since_last_sender_report(0).profile_extension(Vec::new()).build()
        };
        CallEvent::RtcpReceived { packet_types: vec![201], sender_ssrc: 1, referenced_ssrcs: blocks.iter().map(|b| b.0).collect(), reports_audio, reports_video, report_blocks: blocks.iter().map(block).collect(), feedback: Vec::new() }
    }

    /// O outro lado perdeu `percent` % do nosso vídeo.
    pub fn loss(percent: u32) -> CallEvent {
        rtcp(false, true, &[(VIDEO, (percent * 256 / 100).min(255) as u8)])
    }

    pub const DROPPED: CallEvent = CallEvent::OutboundMediaDropped { video_access_units: 1, packets: 10 };

    /// Uma chamada simulada: o relógio anda só quando o teste manda.
    struct Sim {
        rate: RateControl,
        now: Instant,
    }

    impl Sim {
        fn new() -> Self {
            Self { rate: RateControl::default(), now: Instant::now() }
        }
        fn after(&mut self, ms: u64, ev: &CallEvent) -> (u32, usize) {
            self.now += Duration::from_millis(ms);
            self.rate.on_event(ev, self.now);
            assert!((FLOOR..=TIERS[self.rate.tier].max_bitrate).contains(&self.rate.bitrate), "{:?}", self.rate);
            (self.rate.bitrate, self.side())
        }
        fn side(&self) -> usize {
            self.rate.setting().max_size.0
        }
    }

    #[test]
    fn perda_corta_na_hora_e_desce_o_degrau() {
        let mut s = Sim::new();
        assert_eq!(s.after(1000, &loss(50)), (375_000, 640), "metade perdida corta um quarto");
        assert_eq!(s.after(1000, &loss(50)), (281_250, 640));
        assert_eq!(s.after(1000, &loss(50)), (210_938, 640));
        assert_eq!(s.after(1000, &loss(50)), (158_204, 320));
        // Perda que rede sem fio saudável tem não corta.
        let mut s = Sim::new();
        assert_eq!(s.after(1000, &loss(9)), (START, 640));
        assert!(s.after(1000, &loss(12)).0 < START);
    }

    #[test]
    fn descarte_na_fila_corta_sem_relatorio_de_perda() {
        let mut s = Sim::new();
        assert_eq!(s.after(1000, &DROPPED), (350_000, 640));
        // Os avisos do mesmo aperto, um por imagem até o quadro-chave, valem um corte só.
        for _ in 0..10 {
            assert_eq!(s.after(66, &DROPPED).0, 350_000);
        }
        // Só áudio ou correção de erro descartados não falam do vídeo.
        assert_eq!(s.after(5000, &CallEvent::OutboundMediaDropped { video_access_units: 0, packets: 3 }).0, 350_000);
        assert_eq!(s.after(1000, &DROPPED).0, 245_000);
        assert_eq!(s.after(1000, &DROPPED), (171_500, 320));
    }

    #[test]
    fn caminho_limpo_sobe_devagar_ate_o_teto() {
        let mut s = Sim::new();
        let (mut last, mut full, mut bigger) = (s.rate.bitrate, None, None);
        for second in 1..=60 {
            let (rate, side) = s.after(1000, &loss(0));
            assert!(rate >= last && f64::from(rate) <= f64::from(last) * 1.081, "{last} → {rate}");
            last = rate;
            if rate == 700_000 && full.is_none() {
                full = Some(second);
            }
            if side == 960 && bigger.is_none() {
                bigger = Some(second);
            }
        }
        assert_eq!((full, bigger), (Some(5), Some(9)), "o tamanho só cresce 4 s depois de a taxa chegar ao máximo do degrau");
        assert_eq!((last, s.side()), (1_200_000, 960));
        // Relatórios mais frequentes não aceleram a subida.
        let mut s = Sim::new();
        for _ in 0..30 {
            s.after(100, &loss(0));
        }
        assert!(s.rate.bitrate <= 630_000, "{}", s.rate.bitrate);
    }

    #[test]
    fn depois_de_um_corte_espera_e_perto_do_limite_so_sonda() {
        let mut s = Sim::new();
        s.after(1000, &loss(50));
        assert_eq!(s.after(1000, &loss(0)).0, 375_000);
        assert_eq!(s.after(1000, &loss(0)).0, 375_000);
        assert_eq!(s.after(1000, &loss(0)).0, 405_000);
        s.after(1000, &loss(0));
        assert_eq!(s.after(1000, &loss(0)).0, 450_000, "para em 90% de onde a perda começou");
        assert_eq!(s.after(1000, &loss(0)).0, 459_000);
        // Um aperto comprido lembra de onde começou, não de cada corte.
        let mut s = Sim::new();
        for _ in 0..10 {
            s.after(1000, &loss(60));
        }
        assert_eq!((s.rate.bitrate, s.side(), s.rate.limit), (FLOOR, 320, Some(450_000)));
    }

    #[test]
    fn perda_leve_e_constante_nao_prende_a_taxa_no_piso() {
        let mut s = Sim::new();
        for _ in 0..8 {
            s.after(1000, &loss(60));
        }
        assert_eq!((s.rate.bitrate, s.side()), (FLOOR, 320));
        let (mut bigger, mut back) = (None, None);
        for second in 1..=300 {
            let (rate, side) = s.after(1000, &loss(3));
            bigger = bigger.or((side == 640).then_some(second));
            back = back.or((rate == START).then_some(second));
        }
        println!("com 3% constantes: 640 px em {bigger:?} s, {START} bit/s em {back:?} s");
        assert_eq!((s.rate.bitrate, s.side()), (START, 640), "sobe até a partida e não passa dela");
        assert!(bigger.unwrap() < 60 && back.unwrap() < 100);
        // Os 3 s depois do corte valem também aqui.
        s.after(1000, &loss(50));
        assert_eq!((s.after(1000, &loss(3)).0, s.after(1900, &loss(3)).0), (375_000, 375_000));
        assert_eq!(s.after(100, &loss(3)).0, 382_500);
    }

    /// Com a taxa no máximo do degrau de 640 px, sem ter crescido ainda.
    fn at_top() -> Sim {
        let mut s = Sim::new();
        while s.after(1000, &loss(0)).0 < 700_000 {}
        s
    }

    #[test]
    fn perda_leve_acima_da_partida_segura_a_subida() {
        let mut s = Sim::new();
        let rate = s.after(1000, &loss(0)).0;
        assert!(rate > START);
        assert_eq!(s.after(1000, &loss(5)).0, rate);
        assert_eq!((s.after(1000, &loss(0)).0, s.after(1900, &loss(0)).0), (rate, rate));
        assert!(s.after(100, &loss(0)).0 > rate);
        // E recomeça a conta para a imagem crescer.
        let mut s = at_top();
        s.after(3000, &loss(5));
        assert_eq!((s.after(3000, &loss(0)).1, s.after(3900, &loss(0)).1), (640, 640));
        assert_eq!(s.after(1000, &loss(0)).1, 960);
    }

    #[test]
    fn descartes_em_rajada_cortam_a_cada_800_ms_e_a_calma_conta_do_ultimo() {
        let mut s = Sim::new();
        let mut rates = vec![START];
        for _ in 0..30 {
            rates.push(s.after(66, &DROPPED).0);
        }
        rates.dedup();
        assert_eq!(rates, [START, 350_000, 245_000, 171_500]);
        // O último corte foi antes do último aviso.
        assert_eq!(s.after(2950, &loss(0)).0, 171_500);
        assert!(s.after(50, &loss(0)).0 > 171_500);
    }

    #[test]
    fn perda_leve_antes_do_corte_nao_esconde_o_limite() {
        let mut s = Sim::new();
        while s.after(1000, &loss(0)).0 < 1_200_000 {}
        s.after(1000, &loss(3));
        s.after(1000, &loss(30));
        assert_eq!(s.rate.limit, Some(1_080_000));
    }

    #[test]
    fn a_espera_para_crescer_volta_ao_normal_e_recomeca_no_corte() {
        let mut s = at_top();
        while s.after(1000, &loss(0)).1 < 960 {}
        // Corte já fora da provação: a imagem maior serviu.
        s.after(11_000, &loss(30));
        assert_eq!(s.rate.step_up_hold, STEP_UP_HOLD);
        // Falhou uma vez, depois serviu.
        let mut s = at_top();
        while s.after(1000, &loss(0)).1 < 960 {}
        assert!((0..9).any(|_| s.after(1000, &loss(30)).1 < 960));
        assert_eq!(s.rate.step_up_hold, STEP_UP_HOLD * 2);
        while s.after(1000, &loss(0)).1 < 960 {}
        s.after(11_000, &loss(30));
        assert_eq!(s.rate.step_up_hold, STEP_UP_HOLD);

        // O tempo no máximo antes de um corte não conta depois dele.
        let mut s = at_top();
        s.after(3000, &loss(0));
        s.after(1000, &loss(12));
        while s.after(1000, &loss(0)).0 < 700_000 {}
        assert_eq!((s.after(3000, &loss(0)).1, s.after(1000, &loss(0)).1), (640, 960));
    }

    /// Caminho que perde acima de `capacity`, por `seconds`: quantas vezes o tamanho mudou.
    fn changes(capacity: impl Fn(u32) -> u32, seconds: u32) -> usize {
        let mut s = Sim::new();
        let mut sides = vec![s.side()];
        for second in 0..seconds {
            let over = s.rate.bitrate > capacity(second);
            sides.push(s.after(1000, &loss(if over { 20 } else { 0 })).1);
        }
        sides.windows(2).filter(|w| w[0] != w[1]).count()
    }

    #[test]
    fn vai_e_volta_nao_fica_trocando_de_tamanho() {
        // Perda de 1 s a cada 8, por 5 minutos.
        let blips = changes(|second| if second % 8 == 0 { 0 } else { u32::MAX }, 300);
        println!("perda de 1 s a cada 8: {blips} trocas");
        assert!(blips <= 2, "{blips} trocas");
        // Capacidade bem na divisa de cada degrau, por 5 minutos.
        for capacity in [200_000, 250_000, 550_000, 700_000, 750_000] {
            let n = changes(|_| capacity, 300);
            println!("divisa em {capacity}: {n} trocas");
            assert!(n <= 3, "{n} trocas com {capacity} bit/s");
        }
    }

    #[test]
    fn imagem_maior_que_a_rede_nao_aguentou_demora_mais_para_voltar() {
        let mut s = Sim::new();
        let climb = |s: &mut Sim| (1..500).find(|_| s.after(1000, &loss(0)).1 == 960).unwrap();
        climb(&mut s);
        assert_eq!(s.rate.step_up_hold, STEP_UP_HOLD);
        for hold in [8, 16, 32, 64, 64] {
            assert!((0..9).any(|_| s.after(1000, &loss(30)).1 < 960));
            climb(&mut s);
            assert_eq!(s.rate.step_up_hold, Duration::from_secs(hold));
        }
    }

    #[test]
    fn sem_relatorio_de_video_fica_no_ponto_de_partida() {
        let mut s = Sim::new();
        let start = s.rate.setting();
        assert_eq!(start.max_size, (640, 480));
        for ev in [CallEvent::MediaConnected, CallEvent::VideoKeyframeNeeded, rtcp(true, false, &[(AUDIO, 200)]), rtcp(false, false, &[]), rtcp(false, true, &[])] {
            s.after(60_000, &ev);
            assert_eq!(s.rate.setting(), start, "{ev:?}");
        }
    }

    #[test]
    fn perda_do_audio_nao_conta_como_do_video() {
        let mut s = Sim::new();
        // Sem saber qual é qual, vale o pior.
        assert!(s.after(1000, &rtcp(true, true, &[(AUDIO, 128), (VIDEO, 0)])).0 < START);
        let mut s = Sim::new();
        s.after(1000, &rtcp(true, false, &[(AUDIO, 128)]));
        assert!(s.after(1000, &rtcp(true, true, &[(AUDIO, 128), (VIDEO, 0)])).0 > START);
        assert!(s.after(1000, &rtcp(true, true, &[(AUDIO, 0), (VIDEO, 128)])).0 < START);
        // Só o do vídeo conhecido; o relatório traz um pedido sobre o vídeo e o bloco do áudio.
        let mut s = Sim::new();
        s.after(1000, &rtcp(false, true, &[(VIDEO, 0)]));
        assert!(s.after(1000, &rtcp(true, true, &[(AUDIO, 38)])).0 >= START);
        assert!(s.after(1000, &rtcp(true, true, &[(AUDIO, 0), (VIDEO, 128)])).0 < START);
        // Relatório de áudio com mais de um bloco não ensina nada.
        let mut s = Sim::new();
        s.after(1000, &rtcp(true, false, &[(VIDEO, 0), (AUDIO, 0)]));
        assert!(s.after(1000, &rtcp(true, true, &[(AUDIO, 0), (VIDEO, 128)])).0 < START);
    }

    #[test]
    fn a_correcao_de_erro_sai_da_taxa_do_codificador() {
        let fec = VideoFecConfig::default();
        assert!(fec.enabled);
        assert_eq!((video_share(fec, 0), video_share(fec, 5)), (8.0 / 9.0, 8.0 / 9.0));
        assert_eq!((video_share(fec, 6), video_share(VideoFecConfig::disabled(), 6)), (4.0 / 5.0, 1.0));
        let mut s = Sim::new();
        assert_eq!(s.rate.setting().bitrate, 444_444);
        // 5% de perda não corta a taxa, mas a biblioteca dobra a correção.
        s.after(1000, &loss(5));
        assert_eq!((s.rate.bitrate, s.rate.setting().bitrate), (START, 400_000));
    }

    /// `Sim::after` confere piso e teto a cada aviso.
    #[test]
    fn relatorio_absurdo_nao_passa_do_piso_nem_do_teto() {
        let mut s = Sim::new();
        for _ in 0..200 {
            s.after(1000, &rtcp(false, true, &[(VIDEO, 255)]));
            s.after(0, &DROPPED);
        }
        assert_eq!((s.rate.bitrate, s.side()), (FLOOR, 320));
        // Rajada no mesmo instante: um corte só.
        let mut s = Sim::new();
        for _ in 0..10_000 {
            s.after(0, &rtcp(true, true, &[(VIDEO, 255), (VIDEO, 0), (0, 255), (u32::MAX, 1)]));
        }
        assert!(s.rate.bitrate > START / 3, "{}", s.rate.bitrate);
        // Fora de ordem no tempo e valores quaisquer.
        let mut seed = 1u32;
        for _ in 0..50_000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [a, b, c, _] = seed.to_be_bytes();
            let at = s.now;
            if a < 40 {
                s.now -= Duration::from_secs(2);
            }
            s.after(u64::from(b) * 8, &if c == 0 { DROPPED } else { rtcp(a & 1 == 1, a & 2 == 2, &[(u32::from(b), if a & 4 == 4 { c } else { 0 })]) });
            s.now = s.now.max(at);
        }
        for _ in 0..600 {
            s.after(1000, &loss(0));
        }
        assert_eq!((s.rate.bitrate, s.side()), (1_200_000, 960), "e a rede boa volta ao teto");
    }
}
