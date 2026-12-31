// Аудио-бустер: захват звука процесса Rust (WASAPI process loopback),
// программное усиление с лимитером/компрессором и вывод усиленной копии
// на устройство воспроизведения по умолчанию. Файлы игры не изменяются.
//
// Система продолжает воспроизводить оригинал, поэтому к нему добавляется
// усиленная копия: при 100% добавляется тишина (0 дБ), при 200% — копия
// в полную громкость (+6 дБ к сумме), при 300% — копия с двукратным
// усилением (суммарно до +9.5 дБ). Лимитер не даёт усиленной копии клиповать.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde::Serialize;
use wasapi::*;

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};

const SAMPLE_RATE: usize = 48_000;
const CHANNELS: usize = 2;
const FRAME_SAMPLES: usize = CHANNELS;
const FRAME_BYTES: usize = FRAME_SAMPLES * 4;
/// Максимальный запас в кольцевом буфере (2 секунды) — защита от рассинхрона.
const RING_MAX_SAMPLES: usize = SAMPLE_RATE * CHANNELS * 2;
const INIT_TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Clone, Serialize)]
pub struct AudioBoostStatus {
    /// Потоки захвата/вывода реально работают.
    pub running: bool,
    /// Текущий коэффициент усиления (1.0..=3.0).
    pub gain: f32,
    /// PID процесса Rust, звук которого усиливается (0 — не запущен).
    pub pid: u32,
    /// Последняя ошибка (например, игра закрылась).
    pub error: Option<String>,
    /// Имя устройства вывода, на которое сейчас идёт усиленный звук.
    pub device: String,
}

#[derive(Clone, Serialize)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
}

struct Shared {
    ring: Mutex<VecDeque<f32>>,
    gain: Mutex<f32>,
    stop: AtomicBool,
    error: Mutex<Option<String>>,
    device: Mutex<String>,
}

impl Shared {
    fn set_error(&self, msg: String) {
        if let Ok(mut e) = self.error.lock() {
            *e = Some(msg);
        }
        self.stop.store(true, Ordering::SeqCst);
    }
    fn error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|e| e.clone())
    }
}

struct BoosterState {
    running: bool,
    pid: u32,
    threads: Vec<JoinHandle<()>>,
}

pub struct AudioBooster {
    shared: Arc<Shared>,
    state: Mutex<BoosterState>,
}

impl AudioBooster {
    pub fn new() -> Self {
        Self {
            shared: Arc::new(Shared {
                ring: Mutex::new(VecDeque::with_capacity(RING_MAX_SAMPLES)),
                gain: Mutex::new(1.0),
                stop: AtomicBool::new(false),
                error: Mutex::new(None),
                device: Mutex::new(String::new()),
            }),
            state: Mutex::new(BoosterState {
                running: false,
                pid: 0,
                threads: Vec::new(),
            }),
        }
    }

    pub fn status(&self) -> AudioBoostStatus {
        let gain = self.shared.gain.lock().map(|g| *g).unwrap_or(1.0);
        let (running, pid) = match self.state.lock() {
            Ok(s) => (
                s.running && !self.shared.stop.load(Ordering::SeqCst),
                s.pid,
            ),
            Err(_) => (false, 0),
        };
        AudioBoostStatus {
            running,
            gain,
            pid,
            error: self.shared.error(),
            device: self
                .shared
                .device
                .lock()
                .map(|d| d.clone())
                .unwrap_or_default(),
        }
    }

    /// 1.0..=3.0 — общая громкость (100%..300%).
    pub fn set_gain(&self, gain: f32) {
        let g = gain.clamp(1.0, 3.0);
        if let Ok(mut slot) = self.shared.gain.lock() {
            *slot = g;
        }
    }

    pub fn get_gain(&self) -> f32 {
        self.shared.gain.lock().map(|g| *g).unwrap_or(1.0)
    }

    /// Запускает усиление звука процесса Rust. PID ищется автоматически.
    /// `device_id` — ID устройства вывода (None/пусто — устройство по умолчанию).
    pub fn start(&self, gain: f32, device_id: Option<String>) -> Result<AudioBoostStatus, String> {
        let mut st = self.state.lock().map_err(|_| "audio state poisoned".to_string())?;
        self.set_gain(gain);

        if st.running {
            if !self.shared.stop.load(Ordering::SeqCst) {
                return Ok(self.status_locked(&st));
            }
            // Потоки уже завершились по ошибке — подчистим и попробуем снова.
            for h in st.threads.drain(..) {
                let _ = h.join();
            }
            st.running = false;
            st.pid = 0;
        }

        let pids = find_rust_pids();
        let pid = *pids
            .first()
            .ok_or_else(|| "Rust не запущен. Запустите игру и включите усилитель снова.".to_string())?;

        self.shared.stop.store(false, Ordering::SeqCst);
        if let Ok(mut e) = self.shared.error.lock() {
            *e = None;
        }
        if let Ok(mut r) = self.shared.ring.lock() {
            r.clear();
        }

        let (tx, rx) = mpsc::channel::<Result<(), String>>();
        let mut threads = Vec::new();

        let sh_cap = self.shared.clone();
        let tx_cap = tx.clone();
        let cap_handle = thread::Builder::new()
            .name("audio-boost-capture".into())
            .spawn(move || capture_thread(pid, sh_cap, tx_cap))
            .map_err(|e| format!("Не удалось запустить поток захвата: {e}"))?;
        threads.push(cap_handle);

        let sh_ren = self.shared.clone();
        let tx_ren = tx.clone();
        let selected_device = device_id.filter(|d| !d.trim().is_empty());
        let ren_handle = thread::Builder::new()
            .name("audio-boost-output".into())
            .spawn(move || render_thread(sh_ren, tx_ren, selected_device))
            .map_err(|e| format!("Не удалось запустить поток вывода: {e}"))?;
        threads.push(ren_handle);
        drop(tx);

        // Ждём инициализации обоих потоков.
        let mut first_err: Option<String> = None;
        for _ in 0..2 {
            match rx.recv_timeout(INIT_TIMEOUT) {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
                Err(_) => {
                    if first_err.is_none() {
                        first_err = Some("Не удалось инициализировать аудио (таймаут).".into());
                    }
                }
            }
        }

        if let Some(e) = first_err {
            self.shared.stop.store(true, Ordering::SeqCst);
            for h in threads {
                let _ = h.join();
            }
            return Err(e);
        }

        st.running = true;
        st.pid = pid;
        st.threads = threads;
        Ok(self.status_locked(&st))
    }

    fn status_locked(&self, st: &BoosterState) -> AudioBoostStatus {
        AudioBoostStatus {
            running: st.running && !self.shared.stop.load(Ordering::SeqCst),
            gain: self.get_gain(),
            pid: st.pid,
            error: self.shared.error(),
            device: self
                .shared
                .device
                .lock()
                .map(|d| d.clone())
                .unwrap_or_default(),
        }
    }

    pub fn stop(&self) {
        let threads = match self.state.lock() {
            Ok(mut st) => {
                if !st.running {
                    return;
                }
                st.running = false;
                st.pid = 0;
                self.shared.stop.store(true, Ordering::SeqCst);
                std::mem::take(&mut st.threads)
            }
            Err(_) => return,
        };
        for h in threads {
            let _ = h.join();
        }
        if let Ok(mut r) = self.shared.ring.lock() {
            r.clear();
        }
    }
}

impl Drop for AudioBooster {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Список активных устройств вывода звука (для выпадающего списка в UI).
pub fn list_output_devices() -> Result<Vec<AudioDeviceInfo>, String> {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let need_uninit = hr.is_ok();
        let result = (|| -> Result<Vec<AudioDeviceInfo>, String> {
            let enumerator = DeviceEnumerator::new().map_err(|e| format!("Аудиоустройства: {e}"))?;
            let coll = enumerator
                .get_device_collection(Direction::Render)
                .map_err(|e| format!("Список устройств вывода: {e}"))?;
            let mut out = Vec::new();
            for d in &coll {
                if let Ok(dev) = d {
                    if let (Ok(id), Ok(name)) = (dev.get_id(), dev.get_friendlyname()) {
                        out.push(AudioDeviceInfo { id, name });
                    }
                }
            }
            Ok(out)
        })();
        if need_uninit {
            CoUninitialize();
        }
        result
    }
}

/// Список PID процессов RustClient.exe.
fn find_rust_pids() -> Vec<u32> {
    let mut pids = Vec::new();
    unsafe {
        let snap = match CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            Ok(h) => h,
            Err(_) => return pids,
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if name.eq_ignore_ascii_case("rustclient.exe") {
                    pids.push(entry.th32ProcessID);
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    pids
}

/// Лимитер/компрессор: быстрая атака, плавное восстановление, мягкий клиппер.
struct Limiter {
    envelope: f32,
    gain_reduction: f32,
    ceiling: f32,
    release_env: f32,
    release_gain: f32,
}

impl Limiter {
    fn new() -> Self {
        Self {
            envelope: 0.0,
            gain_reduction: 1.0,
            ceiling: 0.9,
            release_env: 0.9997,
            release_gain: 0.9995,
        }
    }

    fn soft_clip(v: f32) -> f32 {
        let a = v.abs();
        if a <= 0.9 {
            v
        } else {
            let over = (a - 0.9) / 0.1;
            v.signum() * (0.9 + 0.1 * over.tanh())
        }
    }

    #[inline]
    fn process_stereo(&mut self, l: f32, r: f32, drive: f32) -> (f32, f32) {
        let xl = l * drive;
        let xr = r * drive;
        let peak = xl.abs().max(xr.abs());
        if peak > self.envelope {
            self.envelope = peak;
        } else {
            self.envelope = self.envelope * self.release_env + peak * (1.0 - self.release_env);
        }
        let target = if self.envelope > self.ceiling {
            self.ceiling / self.envelope
        } else {
            1.0
        };
        if target < self.gain_reduction {
            self.gain_reduction = target;
        } else {
            self.gain_reduction =
                self.gain_reduction + (target - self.gain_reduction) * (1.0 - self.release_gain);
        }
        let g = self.gain_reduction;
        (
            Self::soft_clip(xl * g),
            Self::soft_clip(xr * g),
        )
    }
}

fn capture_thread(pid: u32, shared: Arc<Shared>, init_tx: mpsc::Sender<Result<(), String>>) {
    let init = (|| -> Result<AudioClient, String> {
        windows_core::init_mta().map_err(|e| format!("COM: {e}"))?;
        let desired = WaveFormat::new(32, 32, SampleType::Float, SAMPLE_RATE, CHANNELS, None);
        let mut client = AudioClient::new_application_loopback_client(pid, true)
            .join()
            .map_err(|e| format!("Захват звука Rust недоступен: {e}"))?;
        let mode = StreamMode::EventsShared {
            autoconvert: true,
            buffer_duration_hns: 0,
        };
        client
            .initialize_client(&desired, Direction::Capture, mode, None)
            .map_err(|e| format!("Ошибка инициализации захвата: {e}"))?;
        Ok(client)
    })();

    let mut client = match init {
        Ok(c) => c,
        Err(e) => {
            let _ = init_tx.send(Err(e));
            return;
        }
    };

    let setup = (|| -> Result<(Handle, AudioCaptureClient), String> {
        let h = client
            .set_get_eventhandle()
            .map_err(|e| format!("Событие захвата: {e}"))?;
        let cap = client
            .get_audiocaptureclient()
            .map_err(|e| format!("Клиент захвата: {e}"))?;
        client
            .start_stream()
            .map_err(|e| format!("Старт захвата: {e}"))?;
        Ok((h, cap))
    })();

    let (h_event, capture) = match setup {
        Ok(v) => {
            let _ = init_tx.send(Ok(()));
            v
        }
        Err(e) => {
            let _ = init_tx.send(Err(e));
            return;
        }
    };

    let mut queue: VecDeque<u8> = VecDeque::new();
    let mut limiter = Limiter::new();
    let mut out: Vec<f32> = Vec::with_capacity(8192);
    let mut local_err: Option<String> = None;

    while !shared.stop.load(Ordering::SeqCst) {
        let next = match capture.get_next_packet_size() {
            Ok(n) => n.unwrap_or(0),
            Err(e) => {
                local_err = Some(format!("Ошибка захвата: {e}"));
                break;
            }
        };
        if next > 0 {
            if let Err(e) = capture.read_from_device_to_deque(&mut queue) {
                local_err = Some(format!("Чтение захвата: {e}"));
                break;
            }
        }

        if queue.len() >= FRAME_BYTES {
            let gain = shared.gain.lock().map(|g| *g).unwrap_or(1.0);
            // Добавляемая копия: gain 1.0 → 0 (ничего не добавляем), 3.0 → 2.0.
            let drive = (gain - 1.0).max(0.0);
            out.clear();
            while queue.len() >= FRAME_BYTES {
                let mut b = [0u8; FRAME_BYTES];
                for x in b.iter_mut() {
                    *x = queue.pop_front().unwrap();
                }
                let l = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                let r = f32::from_le_bytes([b[4], b[5], b[6], b[7]]);
                let (yl, yr) = if drive > 0.0 {
                    limiter.process_stereo(l, r, drive)
                } else {
                    (0.0, 0.0)
                };
                out.push(yl);
                out.push(yr);
            }
            if let Ok(mut ring) = shared.ring.lock() {
                let overflow = (ring.len() + out.len()).saturating_sub(RING_MAX_SAMPLES);
                if overflow > 0 {
                    let drain = overflow.min(ring.len());
                    ring.drain(..drain);
                }
                ring.extend(out.iter().copied());
            }
        } else {
            // Держим лимитер в тонусе на тишине.
            let _ = limiter.process_stereo(0.0, 0.0, 0.0);
        }

        // Ждём событие захвата, но не дольше 40 мс — чтобы успеть проверить stop.
        let _ = h_event.wait_for_event(40);
    }

    let _ = client.stop_stream();
    if let Some(e) = local_err {
        shared.set_error(e);
    }
}

fn render_thread(
    shared: Arc<Shared>,
    init_tx: mpsc::Sender<Result<(), String>>,
    device_id: Option<String>,
) {
    let init = (|| -> Result<(AudioClient, RenderClientHandle), String> {
        windows_core::init_mta().map_err(|e| format!("COM: {e}"))?;
        let enumerator = DeviceEnumerator::new().map_err(|e| format!("Аудиоустройства: {e}"))?;
        let device = match device_id.as_deref() {
            Some(id) if !id.is_empty() => {
                let coll = enumerator
                    .get_device_collection(Direction::Render)
                    .map_err(|e| format!("Список устройств вывода: {e}"))?;
                let mut found = None;
                for d in &coll {
                    if let Ok(dev) = d {
                        if dev.get_id().ok().as_deref() == Some(id) {
                            found = Some(dev);
                            break;
                        }
                    }
                }
                found.ok_or_else(|| {
                    "Выбранное устройство вывода не найдено. Выберите устройство из списка заново."
                        .to_string()
                })?
            }
            _ => enumerator
                .get_default_device(Direction::Render)
                .map_err(|e| format!("Устройство вывода по умолчанию не найдено: {e}"))?,
        };
        let device_name = device.get_friendlyname().unwrap_or_default();
        if let Ok(mut d) = shared.device.lock() {
            *d = device_name;
        }
        let mut client = device
            .get_iaudioclient()
            .map_err(|e| format!("Клиент вывода: {e}"))?;
        let desired = WaveFormat::new(32, 32, SampleType::Float, SAMPLE_RATE, CHANNELS, None);
        let (def_time, _min_time) = client
            .get_device_period()
            .map_err(|e| format!("Период устройства: {e}"))?;
        let mode = StreamMode::EventsShared {
            autoconvert: true,
            buffer_duration_hns: def_time,
        };
        client
            .initialize_client(&desired, Direction::Render, mode, None)
            .map_err(|e| format!("Инициализация вывода: {e}"))?;
        let h = client
            .set_get_eventhandle()
            .map_err(|e| format!("Событие вывода: {e}"))?;
        let render = client
            .get_audiorenderclient()
            .map_err(|e| format!("Клиент вывода: {e}"))?;
        Ok((client, RenderClientHandle { h, render }))
    })();

    let (client, rc) = match init {
        Ok(v) => v,
        Err(e) => {
            let _ = init_tx.send(Err(e));
            return;
        }
    };
    let RenderClientHandle { h, render } = rc;

    // Заполняем буфер тишиной перед стартом.
    if let Ok(space) = client.get_available_space_in_frames() {
        if space > 0 {
            let bytes = vec![0u8; space as usize * FRAME_BYTES];
            let _ = render.write_to_device(&bytes, None);
        }
    }
    if let Err(e) = client.start_stream() {
        let _ = init_tx.send(Err(format!("Старт вывода: {e}")));
        return;
    }
    let _ = init_tx.send(Ok(()));

    let mut buf: Vec<f32> = Vec::with_capacity(8192);
    let mut bytes: Vec<u8> = Vec::with_capacity(32768);

    while !shared.stop.load(Ordering::SeqCst) {
        let _ = h.wait_for_event(40);
        let space = match client.get_available_space_in_frames() {
            Ok(s) => s as usize,
            Err(_) => continue,
        };
        if space == 0 {
            continue;
        }
        let want_samples = space * FRAME_SAMPLES;
        buf.clear();
        if let Ok(mut ring) = shared.ring.lock() {
            let take = ring.len().min(want_samples);
            buf.extend(ring.drain(..take));
        }
        buf.resize(want_samples, 0.0);
        bytes.clear();
        for s in &buf {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        if render.write_to_device(&bytes, None).is_err() {
            break;
        }
    }
    let _ = client.stop_stream();
}

/// Небольшая обёртка, чтобы не тащить тип события в сигнатуру замыкания.
struct RenderClientHandle {
    h: Handle,
    render: AudioRenderClient,
}
