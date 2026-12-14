//! Audio capture + analysis for the visualizer. A thread captures one app's
//! audio (process loopback, including its child processes, so browser audio
//! works) or, if that isn't possible, everything the speakers play. It runs
//! only while the engine asks it to (a visualizer is visible and something is
//! playing) and publishes spectrum bands and a waveform ~60 times a second.
//! During silence it stops analysing; when capture fails the engine retries.

use lwe_common::dsp::{SILENCE_RMS, bands, hann, rms};
use realfft::RealFftPlanner;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, E_FAIL, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{IUnknown, Interface, implement};

pub const BANDS: usize = 64;
pub const WAVE: usize = 256;
const FFT_LEN: usize = 2048;
const RATE: u32 = 48_000;
/// Publish analysis at most this often (the renderer draws at most at the fps cap).
const ANALYSIS_INTERVAL: Duration = Duration::from_millis(15);
/// No packets for this long (shared-mode loopback sends none while nothing
/// renders): treat it as silence so the bars fall instead of freezing.
const STALL: Duration = Duration::from_millis(100);
/// After a capture failure, wait this long before the engine may retry.
const RETRY_AFTER: Duration = Duration::from_secs(2);
/// The waveform is drawn from pairs of samples averaged, then boosted (music
/// rarely reaches full scale, and a flat line is uninteresting).
const WAVE_GAIN: f32 = 2.0;

/// Latest analysis, shared with the renderer.
#[derive(Clone, Debug)]
pub struct AudioFrame {
    /// Log-spaced bands, 0..=1.
    pub bands: Vec<f32>,
    /// Recent samples, -1..=1.
    pub wave: Vec<f32>,
    pub level: f32,
    pub updated: Instant,
}

impl Default for AudioFrame {
    fn default() -> Self {
        Self { bands: vec![0.0; BANDS], wave: vec![0.0; WAVE], level: 0.0, updated: Instant::now() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Capture this process and its children (name, for logging).
    App { pid: u32, name: String },
    System,
}

enum Cmd {
    Capture(Target),
    Stop,
}

pub struct Audio {
    /// Swapped wholesale by the worker; readers clone the `Arc`, not the data.
    frame: Arc<Mutex<Arc<AudioFrame>>>,
    failed: Arc<AtomicBool>,
    tx: Sender<Cmd>,
    current: Option<Target>,
    retry_at: Option<Instant>,
}

impl Audio {
    pub fn start() -> Audio {
        let frame = Arc::new(Mutex::new(Arc::new(AudioFrame::default())));
        let failed = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let (shared, flag) = (frame.clone(), failed.clone());
        if let Err(e) = std::thread::Builder::new().name("audio".into()).spawn(move || worker(rx, shared, flag)) {
            crate::log!("audio thread: {e}");
        }
        Audio { frame, failed, tx, current: None, retry_at: None }
    }

    /// What's being captured (None = idle).
    pub fn target(&self) -> Option<&Target> {
        self.current.as_ref()
    }

    /// Capture `target` (no-op if already capturing it); `None` stops capturing.
    /// After a failure, a retry is allowed only after a short delay.
    pub fn set_target(&mut self, target: Option<Target>) {
        if self.failed.swap(false, Ordering::Relaxed) {
            self.current = None;
            self.retry_at = Some(Instant::now() + RETRY_AFTER);
        }
        if target.is_some() && self.retry_at.is_some_and(|t| Instant::now() < t) {
            return;
        }
        if self.current == target {
            return;
        }
        self.current = target.clone();
        let _ = self.tx.send(match target {
            Some(t) => Cmd::Capture(t),
            None => Cmd::Stop,
        });
    }

    /// Capture failed since the last `set_target` (the engine should retry).
    pub fn has_failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }

    /// Stop capturing and end the worker thread.
    pub fn stop(mut self) {
        self.set_target(None);
        // Dropping the sender ends the worker's wait.
    }

    pub fn frame(&self) -> Arc<AudioFrame> {
        self.frame.lock().map(|f| f.clone()).unwrap_or_default()
    }
}

// ------------------------------------------------------------------ capture

#[implement(IActivateAudioInterfaceCompletionHandler, windows::Win32::System::Com::IAgileObject)]
struct Activated {
    /// Event to signal (stored as an integer: event handles are usable from any thread).
    done: isize,
}

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(&self, _op: windows::core::Ref<IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        unsafe { SetEvent(HANDLE(self.done as *mut _)) }
    }
}

impl windows::Win32::System::Com::IAgileObject_Impl for Activated_Impl {}

/// Our capture format: 48 kHz 16-bit stereo; Windows converts to it.
fn format() -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 2,
        nSamplesPerSec: RATE,
        wBitsPerSample: 16,
        nBlockAlign: 4,
        nAvgBytesPerSec: RATE * 4,
        cbSize: 0,
    }
}

/// Shared-mode, event-driven loopback in our format.
fn init_loopback(client: &IAudioClient) -> windows::core::Result<()> {
    unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
            200_000, // 20 ms buffer
            0,
            &format(),
            None,
        )
    }
}

fn process_client(pid: u32) -> windows::core::Result<IAudioClient> {
    unsafe {
        let params = AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: pid,
                    ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                },
            },
        };
        // A VT_BLOB pointing at `params`. ManuallyDrop: PropVariantClear would try
        // to free our stack memory.
        let mut pv: ManuallyDrop<PROPVARIANT> = ManuallyDrop::new(std::mem::zeroed());
        let inner = &mut *pv.Anonymous.Anonymous;
        inner.vt = VT_BLOB;
        inner.Anonymous.blob = BLOB { cbSize: size_of_val(&params) as u32, pBlobData: &params as *const _ as *mut u8 };
        let done = CreateEventW(None, false, false, None)?;
        let handler: IActivateAudioInterfaceCompletionHandler = Activated { done: done.0 as isize }.into();
        let op = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&*pv), &handler);
        let result = op.and_then(|op| {
            if WaitForSingleObject(done, 5000) != WAIT_OBJECT_0 {
                return Err(windows::core::Error::from_hresult(E_FAIL));
            }
            let mut hr = windows::core::HRESULT(0);
            let mut unk: Option<IUnknown> = None;
            op.GetActivateResult(&mut hr, &mut unk)?;
            hr.ok()?;
            unk.ok_or_else(|| windows::core::Error::from_hresult(E_FAIL))?.cast()
        });
        let _ = CloseHandle(done);
        let client: IAudioClient = result?;
        init_loopback(&client)?;
        Ok(client)
    }
}

fn system_client() -> windows::core::Result<IAudioClient> {
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        init_loopback(&client)?;
        Ok(client)
    }
}

struct Capture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    event: HANDLE,
}

impl Capture {
    fn open(target: &Target) -> Option<Capture> {
        let (client, source) = match target {
            Target::App { pid, name } => match process_client(*pid) {
                Ok(c) => (c, name.clone()),
                Err(e) => {
                    crate::log!("audio: can't isolate {name} ({e}); using system audio");
                    (system_client().ok()?, "system audio".into())
                }
            },
            Target::System => (system_client().map_err(|e| crate::log!("audio: system loopback failed: {e}")).ok()?, "system audio".into()),
        };
        unsafe {
            let event = CreateEventW(None, false, false, None).ok()?;
            let capture: Option<IAudioCaptureClient> =
                client.SetEventHandle(event).and_then(|_| client.GetService()).and_then(|c| client.Start().map(|_| c)).ok();
            let Some(capture) = capture else {
                let _ = CloseHandle(event);
                return None;
            };
            crate::log!("audio: capturing {source}");
            Some(Capture { client, capture, event })
        }
    }

    /// Wait up to `ms` for audio and append it (mono, -1..1) to `out`.
    /// Returns how many samples arrived.
    fn read(&self, ms: u32, out: &mut Vec<f32>) -> windows::core::Result<usize> {
        let before = out.len();
        unsafe {
            WaitForSingleObject(self.event, ms);
            loop {
                if self.capture.GetNextPacketSize()? == 0 {
                    return Ok(out.len() - before);
                }
                let mut data = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    out.extend(std::iter::repeat_n(0.0, frames as usize));
                } else {
                    let samples = std::slice::from_raw_parts(data as *const i16, frames as usize * 2);
                    out.extend(samples.as_chunks::<2>().0.iter().map(|lr| (lr[0] as f32 + lr[1] as f32) / 65536.0));
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
            let _ = CloseHandle(self.event);
        }
    }
}

fn publish(shared: &Mutex<Arc<AudioFrame>>, frame: AudioFrame) {
    if let Ok(mut f) = shared.lock() {
        *f = Arc::new(frame);
    }
}

fn worker(rx: Receiver<Cmd>, shared: Arc<Mutex<Arc<AudioFrame>>>, failed: Arc<AtomicBool>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(FFT_LEN);
    let window = hann(FFT_LEN);
    let mut input = fft.make_input_vec();
    let mut spectrum = fft.make_output_vec();
    let mut mags = vec![0.0f32; FFT_LEN / 2];
    let mut history: Vec<f32> = Vec::with_capacity(FFT_LEN * 2);

    // Idle: block until told to capture.
    let mut next = rx.recv().ok();
    while let Some(cmd) = next.take() {
        let Cmd::Capture(target) = cmd else {
            next = rx.recv().ok();
            continue;
        };
        let Some(cap) = Capture::open(&target) else {
            failed.store(true, Ordering::Relaxed);
            next = rx.recv().ok();
            continue;
        };
        history.clear();
        let mut last = Instant::now();
        let mut last_data = Instant::now();
        let mut was_silent = false;
        loop {
            match rx.try_recv() {
                Ok(c) => {
                    next = Some(c);
                    break;
                }
                Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => {}
            }
            match cap.read(20, &mut history) {
                Ok(0) if last_data.elapsed() > STALL => history.extend(std::iter::repeat_n(0.0, RATE as usize / 50)),
                Ok(0) => {}
                Ok(_) => last_data = Instant::now(),
                Err(e) => {
                    // E.g. the output device changed: let the engine retry.
                    crate::log!("audio capture stopped: {e}");
                    failed.store(true, Ordering::Relaxed);
                    break;
                }
            }
            if history.len() > FFT_LEN {
                history.drain(..history.len() - FFT_LEN);
            }
            if last.elapsed() < ANALYSIS_INTERVAL || history.len() < FFT_LEN {
                continue;
            }
            last = Instant::now();
            let recent = &history[FFT_LEN - WAVE * 2..];
            let level = rms(recent);
            // In silence, publish one empty frame and then skip the FFT.
            let silent = level < SILENCE_RMS;
            if silent && was_silent {
                continue;
            }
            was_silent = silent;
            if silent {
                publish(&shared, AudioFrame { level, updated: last, ..Default::default() });
                continue;
            }
            for ((i, s), w) in input.iter_mut().zip(&history).zip(&window) {
                *i = s * w;
            }
            if fft.process(&mut input, &mut spectrum).is_ok() {
                for (m, c) in mags.iter_mut().zip(&spectrum) {
                    *m = c.norm();
                }
            }
            publish(
                &shared,
                AudioFrame {
                    bands: bands(&mags, RATE, FFT_LEN, BANDS),
                    wave: recent.as_chunks::<2>().0.iter().map(|p| (p[0] + p[1]) / 2.0 * WAVE_GAIN).collect(),
                    level,
                    updated: last,
                },
            );
        }
        drop(cap);
        publish(&shared, AudioFrame::default()); // capture stopped: let the visualizer settle
        if next.is_none() {
            next = rx.recv().ok();
        }
    }
}
