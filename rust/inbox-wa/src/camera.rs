//! A própria câmera na chamada: uma thread por câmera ligada abre, codifica e manda para a linha da chamada.
//!
//! `Line` e o reenvio depois de fila cheia são portados do Zeus (`FrameLine` e `capture_frames`, `src/calls.rs`),
//! Copyright (c) 2026 Carmine Paolino, licença MIT: texto completo em `THIRD-PARTY-NOTICES.md`, na raiz do
//! repositório.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, MutexGuard, Weak, mpsc};
use std::time::{Duration, Instant};

use inbox_core::call_audio::async_channel::{self, Receiver, Sender};
use inbox_core::call_camera::{CAMERA_BUSY, CAMERA_FAILED, CAMERA_LOST, CAMERA_NONE, Claim, SharedCamera};
use inbox_core::call_video::{Frame, Frames};
use inbox_video::encoder::{FPS, VideoEncoder, fit};
use tokio::sync::{OwnedSemaphorePermit, watch};
use whatsapp_rust::voip::{CallEvent, TimedVideoFrame, VideoSource};

use crate::video_rate::RateControl;

/// Espera a prévia (ou a câmera anterior desta chamada) soltar a vez. Abrir a câmera no Windows pode levar mais
/// de 2 s, e quem abre só solta depois.
const TURN_LIMIT: Duration = if cfg!(test) { Duration::from_secs(1) } else { Duration::from_secs(8) };
/// Câmera ligada sem mandar imagem por este tempo é dada como perdida.
const STALL: Duration = if cfg!(test) { Duration::from_secs(1) } else { Duration::from_secs(5) };
/// Entre quadros-chave de reenvio: fila cheia porque a rede é curta não se resolve com mais quadros-chave.
const RESYNC_GAP: Duration = Duration::from_millis(500);
const PERIOD: Duration = Duration::from_micros(1_000_000 / FPS as u64);
/// Folga da câmera: um quadro adiantado por isto conta como o da vez.
const SLACK: Duration = Duration::from_millis(10);

/// Por onde os quadros da câmera chegam à biblioteca, a chamada inteira: ela lê de um canal só e não o troca, então
/// câmera nova entra no mesmo canal e na mesma linha do tempo (senão o outro lado fica na última imagem da antiga).
#[derive(Clone)]
pub struct Line {
    tx: Sender<TimedVideoFrame>,
    rx: Receiver<TimedVideoFrame>,
    origin: Instant,
    /// Uma trava só para passar a vez, esvaziar a fila e enviar: câmera atrasada não enfileira nada atrás do
    /// quadro-chave da nova.
    gate: Arc<Mutex<Gate>>,
}

#[derive(Default)]
struct Gate {
    /// Número da câmera que pode enviar.
    current: u64,
    /// Instante do último quadro, em µs desde `origin`.
    latest_us: Option<u64>,
    /// A biblioteca vai começar a ler: até o próximo quadro-chave nada mais serve.
    from_key: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Sent {
    Queued,
    Full,
    /// Esta câmera já não é a da vez.
    Barred,
}

impl Default for Line {
    fn default() -> Self {
        let (tx, rx) = async_channel::bounded(4);
        Self { tx, rx, origin: Instant::now(), gate: Arc::default() }
    }
}

impl Line {
    fn gate(&self) -> MutexGuard<'_, Gate> {
        self.gate.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Só a próxima câmera pode enviar, e o que a anterior deixou na fila sai. Devolve o número dela.
    fn next(&self) -> u64 {
        let mut gate = self.gate();
        gate.current += 1;
        while self.rx.try_recv().is_ok() {}
        gate.current
    }

    /// A câmera não envia mais; não mexe na que já tomou o lugar dela.
    fn bar(&self, camera: u64) {
        let mut gate = self.gate();
        if gate.current == camera {
            gate.current += 1;
            while self.rx.try_recv().is_ok() {}
        }
    }

    /// A chamada conectou: joga fora o que ficou na fila e recomeça no próximo quadro-chave.
    pub fn restart(&self) {
        let mut gate = self.gate();
        gate.from_key = true;
        while self.rx.try_recv().is_ok() {}
    }

    fn send(&self, camera: u64, unit: Vec<u8>, keyframe: bool, captured: Instant) -> Sent {
        let mut gate = self.gate();
        if gate.current != camera {
            return Sent::Barred;
        }
        if gate.from_key && !keyframe {
            return Sent::Queued;
        }
        gate.from_key = false;
        // A biblioteca 0.8.0 descarta imagem com o tempo da anterior.
        let us = (captured.saturating_duration_since(self.origin).as_micros() as u64).max(gate.latest_us.map_or(0, |last| last + 1000));
        gate.latest_us = Some(us);
        // O relógio da biblioteca tem outra origem: a captura vai pela idade.
        let captured_at = whatsapp_rust::wacore::time::Instant::now() - captured.elapsed();
        let frame = TimedVideoFrame::builder().data(unit).timestamp((us * 9 / 100) as u32).captured_at(captured_at).build();
        if self.tx.try_send(frame).is_ok() { Sent::Queued } else { Sent::Full }
    }
}

impl VideoSource for Line {
    fn frames(&self) -> Receiver<Vec<u8>> {
        // A biblioteca lê `timed_frames`.
        async_channel::bounded(1).1
    }
    fn timed_frames(&self) -> Option<Receiver<TimedVideoFrame>> {
        Some(self.rx.clone())
    }
}

/// Para onde vão as imagens da própria câmera que a tela mostra; passa de uma câmera para a outra na troca.
pub type Mirror = Arc<watch::Sender<Option<Arc<Frame>>>>;

type Report = Arc<dyn Fn(u64, Result<(), &'static str>) + Send + Sync>;

/// A vez e a preferência da chamada, nesta ordem.
type Hold = Mutex<Option<(OwnedSemaphorePermit, Option<Claim>)>>;

fn release(hold: &Hold) {
    hold.lock().unwrap_or_else(|e| e.into_inner()).take();
}

/// O que a captura segura e solta depois da câmera; o vigia pode soltar antes.
struct Held(Arc<Hold>);

impl Drop for Held {
    fn drop(&mut self) {
        release(&self.0);
    }
}

/// A câmera ligada (ou abrindo) numa chamada. Soltar para o envio na hora; o aparelho é solto pela thread dela,
/// que devolve a vez logo depois.
pub struct CameraOut {
    /// Número desta câmera na chamada: o que ela avisa depois de trocada não vale.
    pub number: u64,
    pub device: Option<String>,
    line: Line,
    mirror: Mirror,
    running: Arc<AtomicBool>,
    keyframe: Arc<AtomicBool>,
    /// Quanto esta câmera manda; a próxima começa do ponto de partida.
    rate: Arc<Mutex<RateControl>>,
}

impl Drop for CameraOut {
    fn drop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        self.line.bar(self.number);
    }
}

impl CameraOut {
    /// `report` recebe `Ok` quando a câmera abre e, no máximo uma vez, o motivo de ela não abrir ou ter parado;
    /// depois do motivo a câmera já foi solta.
    pub fn start(camera: Option<Arc<SharedCamera>>, device: Option<String>, line: Line, mirror: Option<Mirror>, report: impl Fn(u64, Result<(), &'static str>) + Send + Sync + 'static) -> std::io::Result<Self> {
        let number = line.next();
        let mirror = mirror.unwrap_or_else(|| Arc::new(watch::channel(None).0));
        let (running, keyframe) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicBool::new(false)));
        let rate = Arc::<Mutex<RateControl>>::default();
        // Já aqui, para a prévia começar a soltar a câmera.
        let claim = camera.as_ref().map(SharedCamera::claim);
        let job = Capture { device: device.clone(), line: line.clone(), number, mirror: Arc::downgrade(&mirror), running: running.clone(), keyframe: keyframe.clone(), rate: rate.clone(), report: Arc::new(report) };
        std::thread::Builder::new().name("camera-da-chamada".into()).spawn(move || {
            let end = match camera {
                Some(camera) => job.run(&camera, claim),
                None => Err(CAMERA_NONE),
            };
            if let Err(why) = end {
                give_up(&job.running, &job.report, number, why);
            }
        })?;
        Ok(Self { number, device, line, mirror, running, keyframe, rate })
    }

    /// O próximo quadro sai como quadro-chave.
    pub fn force_keyframe(&self) {
        self.keyframe.store(true, Ordering::SeqCst);
    }

    /// O que a biblioteca avisou sobre a rede muda o que sai a partir do próximo quadro.
    pub fn on_event(&self, ev: &CallEvent) {
        lock_rate(&self.rate).on_event(ev, Instant::now());
    }

    #[cfg(test)]
    pub fn setting(&self) -> crate::video_rate::Setting {
        lock_rate(&self.rate).setting()
    }

    pub fn frames(&self) -> Frames {
        self.mirror.subscribe()
    }

    pub fn mirror(&self) -> Mirror {
        self.mirror.clone()
    }
}

fn lock_rate(rate: &Mutex<RateControl>) -> MutexGuard<'_, RateControl> {
    rate.lock().unwrap_or_else(|e| e.into_inner())
}

/// Avisa o motivo, uma vez só, se a câmera ainda era querida.
fn give_up(running: &AtomicBool, report: &Report, number: u64, why: &'static str) {
    if running.swap(false, Ordering::SeqCst) {
        report(number, Err(why));
    }
}

struct Capture {
    device: Option<String>,
    line: Line,
    number: u64,
    /// Fraco: captura presa na leitura não segura aberta a conexão da própria imagem.
    mirror: Weak<watch::Sender<Option<Arc<Frame>>>>,
    running: Arc<AtomicBool>,
    keyframe: Arc<AtomicBool>,
    rate: Arc<Mutex<RateControl>>,
    report: Report,
}

impl Capture {
    fn wanted(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// No Windows a leitura não tem prazo: a câmera que para sem erro prende a thread de captura. O vigia dá a câmera
    /// como perdida e devolve a vez; o aparelho só é solto quando (e se) a leitura voltar. Cada imagem é um aviso no
    /// canal, e a captura que acaba o fecha.
    fn watch(&self, held: &Held) -> Result<mpsc::Sender<()>, &'static str> {
        let (beat, beats) = mpsc::channel();
        let held = held.0.clone();
        let (number, running, report) = (self.number, self.running.clone(), self.report.clone());
        std::thread::Builder::new()
            .name("vigia-da-camera".into())
            .spawn(move || {
                loop {
                    match beats.recv_timeout(STALL) {
                        Ok(()) => {}
                        // A captura acabou e solta a vez ela mesma, depois da câmera.
                        Err(RecvTimeoutError::Disconnected) => return,
                        Err(RecvTimeoutError::Timeout) => break,
                    }
                }
                eprintln!("[câmera] sem imagem há {} s", STALL.as_secs());
                release(&held);
                give_up(&running, &report, number, CAMERA_LOST);
            })
            .map_err(|_| CAMERA_FAILED)?;
        Ok(beat)
    }

    /// `Ok`: ninguém mais a quer. Na saída solta a câmera, depois a vez, depois a preferência.
    fn run(&self, camera: &SharedCamera, claim: Option<Claim>) -> Result<(), &'static str> {
        let turn = camera.wait_turn(TURN_LIMIT, || self.wanted()).ok_or(CAMERA_BUSY)?;
        let held = Held(Arc::new(Mutex::new(Some((turn, claim)))));
        let mut stream = camera.open(self.device.as_deref())?;
        if !self.wanted() {
            return Ok(());
        }
        (self.report)(self.number, Ok(()));
        let beat = self.watch(&held)?;
        let mut setting = lock_rate(&self.rate).setting();
        let mut encoder = VideoEncoder::new(setting.bitrate);
        let mut due = Instant::now();
        // Um quadro não chegou à biblioteca: o outro lado perdeu a referência, e só um quadro-chave serve.
        let mut resync = false;
        let mut resynced: Option<Instant> = None;
        while self.wanted() {
            let frame = match stream.read() {
                Ok(Some(frame)) => {
                    let _ = beat.send(());
                    frame
                }
                Ok(None) => continue,
                Err(e) => {
                    eprintln!("[câmera] parou: {e:#}");
                    return Err(CAMERA_LOST);
                }
            };
            let captured = Instant::now();
            if captured + SLACK < due {
                continue;
            }
            due = (due + PERIOD).max(captured);
            let wanted = lock_rate(&self.rate).setting();
            if wanted.max_size != setting.max_size {
                eprintln!("[câmera] envio de até {} px, {} kbit/s", wanted.max_size.0, wanted.bitrate / 1000);
            }
            setting = wanted;
            encoder.set_bitrate(setting.bitrate);
            // Tamanho novo sai por quadro-chave.
            let frame = fit(&frame, setting.max_size);
            if !(resync && resynced.is_some_and(|at| at.elapsed() < RESYNC_GAP)) {
                let forced = self.keyframe.swap(false, Ordering::SeqCst) || resync;
                let out = encoder.encode(&frame, forced).map_err(|e| {
                    eprintln!("[câmera] não codificou: {e:#}");
                    CAMERA_LOST
                })?;
                match out.unit.map(|unit| self.line.send(self.number, unit, out.keyframe, captured)) {
                    None => {}
                    Some(Sent::Queued) => resync &= !out.keyframe,
                    Some(Sent::Full) => {
                        resync = true;
                        resynced = Some(Instant::now());
                    }
                    Some(Sent::Barred) => return Ok(()),
                }
            }
            if self.wanted()
                && let Some(mirror) = self.mirror.upgrade()
            {
                mirror.send_modify(|last| {
                    let seq = last.as_ref().map_or(1, |f| f.seq.wrapping_add(1));
                    *last = Some(Arc::new(Frame { seq, ..frame }));
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use inbox_core::call_camera::{CallCamera, CameraDevice, CameraStream, FakeCamera};

    fn is_key(unit: &[u8]) -> bool {
        unit.windows(4).any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 5)
    }

    fn fake() -> (Arc<SharedCamera>, impl Fn() -> (usize, usize)) {
        let fake = FakeCamera::new(&[("a", "Primeira"), ("b", "Segunda"), ("ocupada", "Em uso")]);
        let (opened, released) = (fake.opened.clone(), fake.released.clone());
        (SharedCamera::new(Arc::new(fake)), move || (opened.load(Ordering::SeqCst), released.load(Ordering::SeqCst)))
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(10), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// O que a biblioteca faz: lê o canal que `timed_frames` deu no começo.
    fn read(rx: &Receiver<TimedVideoFrame>) -> TimedVideoFrame {
        let start = Instant::now();
        loop {
            match rx.try_recv() {
                Ok(frame) => return frame,
                Err(_) => {
                    assert!(start.elapsed() < Duration::from_secs(10), "sem quadro");
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        }
    }

    fn start(camera: &Arc<SharedCamera>, device: &str, line: &Line) -> CameraOut {
        CameraOut::start(Some(camera.clone()), Some(device.into()), line.clone(), None, |_, _| {}).unwrap()
    }

    #[test]
    fn a_camera_chega_a_biblioteca_a_15_por_segundo_com_quadro_chave_no_comeco() {
        let ((camera, counts), line) = (fake(), Line::default());
        let rx = line.timed_frames().unwrap();
        let out = start(&camera, "a", &line);
        let own = out.frames();
        let units: Vec<_> = (0..15).map(|_| read(&rx)).collect();
        assert!(is_key(&units[0].data) && !is_key(&units[1].data));
        assert!(units.windows(2).all(|w| w[1].timestamp > w[0].timestamp));
        // 14 intervalos a 15 por segundo são ~0,93 s; a câmera falsa entrega uns 30.
        let span = f64::from(units[14].timestamp - units[0].timestamp) / 90_000.0;
        assert!((0.8..2.0).contains(&span), "{span} s");
        let seen = own.borrow().clone().unwrap();
        assert_eq!((seen.width, seen.height), (640, 480));
        out.force_keyframe();
        assert!((0..3).any(|_| is_key(&read(&rx).data)), "pedido de quadro-chave");
        drop(out);
        until("solta", || counts() == (1, 1));
        assert!(rx.try_recv().is_err(), "nada sai depois de desligar");
    }

    #[test]
    fn a_troca_segue_no_mesmo_canal_e_na_mesma_linha_do_tempo() {
        let ((camera, counts), line) = (fake(), Line::default());
        let rx = line.timed_frames().unwrap();
        let first = start(&camera, "a", &line);
        let last = (0..4).map(|_| read(&rx).timestamp).last().unwrap();
        let mirror = first.mirror();
        drop(first);
        let second = CameraOut::start(Some(camera.clone()), Some("b".into()), line.clone(), Some(mirror), |_, _| {}).unwrap();
        let next = read(&rx);
        assert!(is_key(&next.data) && next.timestamp > last);
        assert_eq!(counts(), (2, 1), "a primeira foi solta antes de a segunda abrir");
        drop(second);
        until("solta", || counts() == (2, 2));
    }

    #[test]
    fn fila_cheia_volta_por_quadro_chave() {
        let ((camera, _), line) = (fake(), Line::default());
        let rx = line.timed_frames().unwrap();
        let out = start(&camera, "a", &line);
        // Ninguém lê, como enquanto chama: a fila enche e a própria imagem não engasga.
        until("cheia", || rx.is_full());
        let mut own = out.frames();
        let before = own.borrow_and_update().as_ref().unwrap().seq;
        std::thread::sleep(Duration::from_millis(1200));
        let shown = own.borrow_and_update().as_ref().unwrap().seq - before;
        assert!(shown >= 8, "só {shown} imagens em 1,2 s");
        for _ in 0..4 {
            read(&rx);
        }
        assert!(is_key(&read(&rx).data), "sem a referência perdida, só quadro-chave serve");
    }

    #[test]
    fn ligar_e_desligar_rapido_nao_prende_a_camera() {
        let ((camera, counts), line) = (fake(), Line::default());
        for _ in 0..20 {
            drop(start(&camera, "a", &line));
        }
        let last = start(&camera, "a", &line);
        read(&line.timed_frames().unwrap());
        drop(last);
        until("solta", || counts().0 == counts().1 && !camera.claimed());
        assert!(camera.wait_turn(Duration::ZERO, || true).is_some(), "a vez voltou");
    }

    fn report_of(camera: Option<Arc<SharedCamera>>, device: &str) -> Vec<Result<(), &'static str>> {
        let (tx, rx) = std::sync::mpsc::channel();
        let _out = CameraOut::start(camera, Some(device.into()), Line::default(), None, move |_, out| tx.send(out).unwrap()).unwrap();
        // O canal fecha quando a thread acaba.
        std::iter::from_fn(|| rx.recv_timeout(Duration::from_secs(10)).ok()).collect()
    }

    /// Entrega um tamanho e depois outro, e então morre.
    struct Odd;
    struct OddStream(u32);
    impl CallCamera for Odd {
        fn devices(&self) -> Vec<CameraDevice> {
            vec![CameraDevice { id: "a".into(), name: "Estranha".into() }]
        }
        fn open(&self, _: &str) -> anyhow::Result<Box<dyn CameraStream>> {
            Ok(Box::new(OddStream(0)))
        }
    }
    impl CameraStream for OddStream {
        fn read(&mut self) -> anyhow::Result<Option<Frame>> {
            std::thread::sleep(Duration::from_millis(70));
            self.0 += 1;
            let (width, height) = match self.0 {
                1..=2 => (640, 480),
                3..=4 => (1280, 720),
                _ => anyhow::bail!("desconectada"),
            };
            Ok(Some(Frame { width, height, rotation: 0, seq: 0, i420: vec![90; width * height * 3 / 2] }))
        }
    }

    #[test]
    fn sem_camera_ocupada_ou_que_para_diz_o_motivo() {
        use inbox_core::call_camera::CAMERA_FAILED;
        assert_eq!(report_of(None, "a"), [Err(CAMERA_NONE)]);
        assert_eq!(report_of(Some(SharedCamera::new(Arc::new(FakeCamera::default()))), "a"), [Err(CAMERA_NONE)]);
        assert_eq!(report_of(Some(fake().0), "ocupada"), [Err(CAMERA_FAILED)]);
        assert_eq!(report_of(Some(SharedCamera::new(Arc::new(Odd))), "a"), [Ok(()), Err(CAMERA_LOST)]);
        // Outra conta em chamada com a câmera: espera o prazo e desiste.
        let camera = fake().0;
        let turn = camera.wait_turn(Duration::ZERO, || true);
        assert_eq!(report_of(Some(camera.clone()), "a"), [Err(CAMERA_BUSY)]);
        drop(turn);
        assert!(!camera.claimed());
    }

    #[test]
    fn tamanho_que_muda_no_meio_recomeca_por_quadro_chave() {
        let line = Line::default();
        let rx = line.timed_frames().unwrap();
        let _out = start(&SharedCamera::new(Arc::new(Odd)), "a", &line);
        let keys: Vec<bool> = (0..4).map(|_| is_key(&read(&rx).data)).collect();
        assert_eq!(keys, [true, false, true, false]);
    }

    /// Manda uma imagem e prende a leitura até o teste soltar.
    struct Stuck(Arc<(Mutex<bool>, std::sync::Condvar)>);
    struct StuckStream(Arc<(Mutex<bool>, std::sync::Condvar)>, bool);
    impl CallCamera for Stuck {
        fn devices(&self) -> Vec<CameraDevice> {
            vec![CameraDevice { id: "a".into(), name: "Presa".into() }]
        }
        fn open(&self, _: &str) -> anyhow::Result<Box<dyn CameraStream>> {
            Ok(Box::new(StuckStream(self.0.clone(), false)))
        }
    }
    impl CameraStream for StuckStream {
        fn read(&mut self) -> anyhow::Result<Option<Frame>> {
            if std::mem::replace(&mut self.1, true) {
                let (free, bell) = &*self.0;
                drop(bell.wait_while(free.lock().unwrap(), |free| !*free).unwrap());
                anyhow::bail!("voltou com erro");
            }
            Ok(Some(Frame { width: 640, height: 480, rotation: 0, seq: 0, i420: vec![90; 640 * 480 * 3 / 2] }))
        }
    }

    #[test]
    fn leitura_que_nunca_volta_devolve_a_vez() {
        let free = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let camera = SharedCamera::new(Arc::new(Stuck(free.clone())));
        let (tx, reports) = mpsc::channel();
        let out = CameraOut::start(Some(camera.clone()), Some("a".into()), Line::default(), None, move |_, out| tx.send(out).unwrap()).unwrap();
        let own = out.frames();
        let next = || reports.recv_timeout(Duration::from_secs(10));
        assert_eq!((next(), next()), (Ok(Ok(())), Ok(Err(CAMERA_LOST))));
        until("vez devolvida", || !camera.claimed());
        assert!(camera.wait_turn(Duration::ZERO, || true).is_some());
        drop(out);
        assert!(own.has_changed().is_err(), "a conexão da própria imagem fecha com a leitura ainda presa");
        *free.0.lock().unwrap() = true;
        free.1.notify_all();
        assert!(next().is_err(), "o motivo sai uma vez só");

        // Desligada com a leitura presa: a vez volta do mesmo jeito, sem motivo a dar.
        *free.0.lock().unwrap() = false;
        let out = start(&camera, "a", &Line::default());
        until("ligou", || out.frames().borrow().is_some());
        drop(out);
        until("vez devolvida", || !camera.claimed());
        *free.0.lock().unwrap() = true;
        free.1.notify_all();
    }
}
