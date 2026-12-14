//! Áudio do aparelho para as chamadas de voz: microfone e alto-falante pelo
//! `cpal` (WASAPI no Windows, ALSA no Linux), cancelamento de eco e supressão
//! de ruído pelo `sonora`, toques sintetizados.
//!
//! Threads de uma chamada aberta:
//! - callback de saída (thread do `cpal`): tira quadros do canal `speaker`
//!   sem esperar, reamostra para o aparelho e guarda o que tocou (de volta a
//!   16 kHz) como referência do eco;
//! - callback de entrada (thread do `cpal`): só copia o bloco do microfone
//!   para a thread `inbox-audio-mic`;
//! - `inbox-audio-mic`: reamostra para 16 kHz mono, processa em blocos de
//!   10 ms (eco + ruído) contra a referência e entrega quadros de 960 no canal
//!   `mic`, descartando se o motor não der vazão.
//!
//! Os canais entregues em `open()` não mudam durante a chamada: trocar de
//! saída só troca o fluxo do aparelho atrás deles.
//!
//! Toques: thread `inbox-audio-toque` com um fluxo de saída próprio, que
//! termina com rampa de 60 ms ao parar.

mod convert;
mod device;
mod echo;
mod tones;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use cpal::Stream;
use inbox_core::call_audio::{
    AudioDevice, CallAudio, CallAudioPorts, FRAME_SAMPLES, SAMPLE_RATE, Tone,
};

use convert::{Framer, Linear, MicConverter, SpeakerConverter};
use device::log;
use echo::{CHUNK, Echo};
use tones::ToneGen;

/// Quadros em fila em cada sentido (8 × 60 ms).
const QUEUE: usize = 8;
/// Atraso máximo aceito no microfone e na referência antes de descartar o
/// mais antigo (250 ms a 16 kHz).
const BACKLOG: usize = SAMPLE_RATE as usize / 4;
/// Duração da rampa de saída do toque.
const TONE_FADE: Duration = Duration::from_millis(60);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Áudio real do aparelho. Uma chamada por vez.
#[derive(Default)]
pub struct DeviceAudio {
    /// Saída escolhida (`None` = padrão do sistema).
    chosen: Mutex<Option<String>>,
    /// A chamada aberta, se houver; quem a mantém viva é o `guard`.
    call: Mutex<Weak<Call>>,
    ringing: Mutex<Option<Ringing>>,
}

impl DeviceAudio {
    pub fn new() -> Self {
        Self::default()
    }
}

/// O que a referência do eco guarda: o que tocou, a 16 kHz.
type FarEnd = Arc<Mutex<VecDeque<f32>>>;

struct Call {
    speaker: async_channel::Receiver<Vec<i16>>,
    far: FarEnd,
    output: Mutex<Option<Stream>>,
    input: Mutex<Option<Stream>>,
    stop: Arc<AtomicBool>,
}

impl Call {
    /// Liga a saída no dispositivo, trocando a anterior se houver.
    fn connect_output(&self, device: &cpal::Device) -> anyhow::Result<()> {
        let config = device::output_config(device)?;
        let rate = config.sample_rate();
        let mut conv = SpeakerConverter::new(rate, config.channels());
        let mut down = Linear::new(rate, SAMPLE_RATE);
        let rx = self.speaker.clone();
        let far = Arc::clone(&self.far);
        let mut played: Vec<f32> = Vec::new();
        let stream = device::play(device, &config, move |out| {
            played.clear();
            conv.fill(
                out,
                || rx.try_recv().ok(),
                |s| down.push(s, |r| played.push(r)),
            );
            // Sem esperar: se a thread do microfone estiver lendo, perde este
            // pedaço da referência, nunca trava o áudio.
            if let Ok(mut far) = far.try_lock() {
                far.extend(played.iter().copied());
                let extra = far.len().saturating_sub(BACKLOG);
                far.drain(..extra);
            }
        })?;
        let old = lock(&self.output).replace(stream);
        drop(old);
        lock(&self.far).clear();
        Ok(())
    }
}

/// Mantém a chamada viva; soltar fecha microfone e alto-falante.
struct CallGuard(Arc<Call>);

impl Drop for CallGuard {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Release);
        drop(lock(&self.0.input).take());
        drop(lock(&self.0.output).take());
    }
}

/// Thread do microfone: converte, cancela o eco e monta os quadros.
fn mic_thread(
    raw: mpsc::Receiver<Vec<f32>>,
    mut conv: MicConverter,
    far: FarEnd,
    mic: async_channel::Sender<Vec<i16>>,
    stop: Arc<AtomicBool>,
) {
    let mut echo = Echo::new(true);
    let mut framer = Framer::new(FRAME_SAMPLES);
    let mut reference = [0.0f32; CHUNK];
    loop {
        match raw.recv_timeout(Duration::from_millis(100)) {
            Ok(block) => conv.push(&block),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if stop.load(Ordering::Acquire) || mic.is_closed() {
            break;
        }
        conv.trim(BACKLOG);
        while let Some(mut chunk) = conv.pop(CHUNK) {
            {
                let mut far = lock(&far);
                let n = far.len().min(CHUNK);
                for (r, s) in reference
                    .iter_mut()
                    .zip(far.drain(..n).chain(std::iter::repeat(0.0)))
                {
                    *r = s;
                }
            }
            echo.render(&reference);
            echo.capture(&mut chunk);
            framer.push(&chunk, |frame| {
                // Cheio = o motor não está lendo; descarta em vez de acumular.
                let _ = mic.try_send(frame);
            });
        }
    }
}

/// Um toque tocando. Soltar para o toque (com rampa).
struct Ringing {
    tone: Tone,
    _stop: mpsc::Sender<()>,
}

fn start_ring(tone: Tone, chosen: Option<String>) -> Option<Ringing> {
    let (stop, stopped) = mpsc::channel::<()>();
    let spawned = std::thread::Builder::new()
        .name("inbox-audio-toque".into())
        .spawn(move || {
            let run = || -> anyhow::Result<()> {
                let device = device::find_output(chosen.as_deref())?;
                let config = device::output_config(&device)?;
                let rate = config.sample_rate();
                let channels = usize::from(config.channels().max(1));
                let fading = Arc::new(AtomicBool::new(false));
                let fade_step = 1.0 / (rate as f32 * TONE_FADE.as_secs_f32()).max(1.0);
                let mut tone_gen = ToneGen::new(tone, rate);
                let mut gain = 1.0f32;
                let fading_cb = Arc::clone(&fading);
                let _stream = device::play(&device, &config, move |out| {
                    let fade = fading_cb.load(Ordering::Relaxed);
                    for frame in out.chunks_exact_mut(channels) {
                        if fade {
                            gain = (gain - fade_step).max(0.0);
                        }
                        frame.fill(tone_gen.next_sample() * gain);
                    }
                })?;
                // Toca até soltarem o `Ringing`.
                let _ = stopped.recv();
                fading.store(true, Ordering::Relaxed);
                std::thread::sleep(TONE_FADE + Duration::from_millis(20));
                Ok(())
            };
            if let Err(e) = run() {
                log(format!("toque não tocou: {e:#}"));
            }
        });
    match spawned {
        Ok(_) => Some(Ringing { tone, _stop: stop }),
        Err(e) => {
            log(format!("sem thread para o toque: {e}"));
            None
        }
    }
}

impl CallAudio for DeviceAudio {
    fn open(&self) -> anyhow::Result<CallAudioPorts> {
        let chosen = lock(&self.chosen).clone();
        let output = device::find_output(chosen.as_deref())?;
        let input = device::default_input()?;
        let in_config = device::input_config(&input)?;

        let (mic_tx, mic_rx) = async_channel::bounded(QUEUE);
        let (speaker_tx, speaker_rx) = async_channel::bounded(QUEUE);
        let stop = Arc::new(AtomicBool::new(false));
        let call = Arc::new(Call {
            speaker: speaker_rx,
            far: Arc::new(Mutex::new(VecDeque::new())),
            output: Mutex::new(None),
            input: Mutex::new(None),
            stop: Arc::clone(&stop),
        });
        call.connect_output(&output)?;

        let (raw_tx, raw_rx) = mpsc::sync_channel::<Vec<f32>>(64);
        let in_stream = device::record(&input, &in_config, move |block| {
            let _ = raw_tx.try_send(block.to_vec());
        })?;
        *lock(&call.input) = Some(in_stream);

        let conv = MicConverter::new(in_config.sample_rate(), in_config.channels());
        let far = Arc::clone(&call.far);
        std::thread::Builder::new()
            .name("inbox-audio-mic".into())
            .spawn(move || mic_thread(raw_rx, conv, far, mic_tx, stop))
            .map_err(|e| anyhow::anyhow!("sem thread para o microfone: {e}"))?;

        *lock(&self.call) = Arc::downgrade(&call);
        Ok(CallAudioPorts {
            mic: mic_rx,
            speaker: speaker_tx,
            guard: Box::new(CallGuard(call)),
        })
    }

    fn ring(&self, tone: Option<Tone>) {
        let mut ringing = lock(&self.ringing);
        if ringing.as_ref().map(|r| r.tone) == tone {
            return;
        }
        *ringing = None;
        if let Some(tone) = tone {
            *ringing = start_ring(tone, lock(&self.chosen).clone());
        }
    }

    fn devices(&self) -> Vec<AudioDevice> {
        device::outputs()
    }

    fn set_device(&self, id: Option<&str>) -> anyhow::Result<()> {
        // A chamada aberta continua na saída antiga se a nova falhar.
        let switched = device::find_output(id).and_then(|device| {
            let call = lock(&self.call).upgrade();
            call.map_or(Ok(()), |call| call.connect_output(&device))
        });
        if let Err(e) = switched {
            log(format!("troca de saída falhou: {e:#}"));
            return Err(e);
        }
        *lock(&self.chosen) = id.map(str::to_owned);
        let mut ringing = lock(&self.ringing);
        if let Some(tone) = ringing.as_ref().map(|r| r.tone) {
            *ringing = None;
            *ringing = start_ring(tone, id.map(str::to_owned));
        }
        Ok(())
    }

    fn device(&self) -> Option<String> {
        lock(&self.chosen).clone()
    }
}
