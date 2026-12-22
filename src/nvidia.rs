//! Optional NVML backend. The library owns the opaque device for its whole lifetime.
use super::*;
use libloading::Library;
use std::ffi::{CString, c_void};
type Device = *mut c_void;
#[repr(C)]
#[derive(Default)]
struct MemoryV2 {
    version: u32,
    total: u64,
    reserved: u64,
    free: u64,
    used: u64,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Record {
    pid: u32,
    time: u64,
    sm: u32,
    memory: u32,
    encoder: u32,
    decoder: u32,
}
// GPU chart reports SM only. Power uses the busiest reported engine
// per PID to include video-only work without summing concurrent engines.
pub type Load = (u32, f64, f64);
pub fn load(pid: u32, sm: u32, enc: u32, dec: u32) -> Load {
    let valid = |v| if v <= 100 { v } else { 0 };
    let sm = valid(sm);
    (pid, sm as f64, sm.max(valid(enc)).max(valid(dec)) as f64)
}
// Both v3 queries return nvmlProcessInfo_t. A C+G process is in both
// lists with its entire allocation, even when its engines are idle.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessInfo {
    pid: u32,
    used: u64,
    gpu_instance: u32,
    compute_instance: u32,
}
pub type Allocations = std::collections::HashMap<u32, u64>;
fn collect_memory(out: &mut Allocations, rows: &[ProcessInfo]) {
    for row in rows {
        if row.used != u64::MAX && row.used > 0 {
            let bytes = out.entry(row.pid).or_default();
            *bytes = (*bytes).max(row.used);
        }
    }
}
pub struct Nvidia {
    lib: Library,
    device: Device,
    pub name: String,
    pub index: Option<u32>,
    buffer: Vec<Record>,
    clients: Vec<ProcessInfo>,
    shutdown: unsafe extern "C" fn() -> i32,
}
impl Drop for Nvidia {
    fn drop(&mut self) {
        unsafe {
            (self.shutdown)();
        }
    }
}
impl Nvidia {
    pub fn open(address: &str) -> Option<Self> {
        let id = CString::new(address).ok()?;
        // SAFETY: Linux NVML C ABI. Resolve shutdown before init and keep the
        // library loaded until Drop. All calls use this thread's initialized handle.
        unsafe {
            let lib = Library::new("libnvidia-ml.so.1").ok()?;
            let shutdown = *lib.get(b"nvmlShutdown").ok()?;
            if lib
                .get::<unsafe extern "C" fn() -> i32>(b"nvmlInit_v2")
                .ok()?()
                != 0
            {
                return None;
            }
            let mut nv = Self {
                lib,
                device: std::ptr::null_mut(),
                name: String::new(),
                index: None,
                buffer: vec![Record::default(); 128],
                clients: vec![ProcessInfo::default(); 32],
                shutdown,
            };
            let handle = nv
                .lib
                .get::<unsafe extern "C" fn(*const libc::c_char, *mut Device) -> i32>(
                    b"nvmlDeviceGetHandleByPciBusId_v2",
                )
                .ok()?;
            if handle(id.as_ptr(), &mut nv.device) != 0 {
                return None;
            }
            let mut name = [0u8; 128];
            if let Ok(f) = nv
                .lib
                .get::<unsafe extern "C" fn(Device, *mut u8, u32) -> i32>(b"nvmlDeviceGetName")
                && f(nv.device, name.as_mut_ptr(), 128) == 0
            {
                nv.name = String::from_utf8_lossy(&name)
                    .trim_end_matches('\0')
                    .trim_start_matches("NVIDIA GeForce ")
                    .trim_end_matches(" Laptop GPU")
                    .into();
            }
            nv.index = nv.scalar(b"nvmlDeviceGetIndex");
            Some(nv)
        }
    }
    fn scalar(&self, symbol: &[u8]) -> Option<u32> {
        let mut out = 0;
        unsafe {
            let f = self
                .lib
                .get::<unsafe extern "C" fn(Device, *mut u32) -> i32>(symbol)
                .ok()?;
            (f(self.device, &mut out) == 0).then_some(out)
        }
    }
    pub fn allocations(&mut self) -> Option<Allocations> {
        type Query = unsafe extern "C" fn(Device, *mut u32, *mut ProcessInfo) -> i32;
        let mut out = Allocations::new();
        let mut supported = false;
        for symbol in [
            "nvmlDeviceGetGraphicsRunningProcesses_v3",
            "nvmlDeviceGetComputeRunningProcesses_v3",
        ] {
            // SAFETY: v3 uses the same process layout for graphics and compute.
            // Count is the allocated capacity on entry and records written on success.
            let Ok(query) = (unsafe { self.lib.get::<Query>(symbol.as_bytes()) }) else {
                continue;
            };
            for _ in 0..3 {
                let mut n = self.clients.len() as u32;
                match unsafe { query(self.device, &mut n, self.clients.as_mut_ptr()) } {
                    0 => {
                        supported = true;
                        collect_memory(&mut out, self.clients.get(..n as usize)?);
                        break;
                    }
                    7 if n <= 65536 => self.clients.resize(n as usize, ProcessInfo::default()),
                    _ => break,
                }
            }
        }
        supported.then_some(out)
    }
    fn memory(&self) -> [Num; 2] {
        // NVML v2 separates driver reservations from used memory, like nvidia-smi.
        let mut info = MemoryV2 {
            version: size_of::<MemoryV2>() as u32 | (2 << 24),
            ..Default::default()
        };
        unsafe {
            if let Ok(f) = self
                .lib
                .get::<unsafe extern "C" fn(Device, *mut MemoryV2) -> i32>(
                    b"nvmlDeviceGetMemoryInfo_v2",
                )
                && f(self.device, &mut info) == 0
            {
                return [Some(info.used as f64), Some(info.total as f64)];
            }
        }
        [None; 2]
    }
    pub fn sample(&self) -> [Num; 5] {
        let [used, total] = self.memory();
        let mut util = [0u32; 2];
        let mut temp = 0;
        unsafe {
            let load = self
                .lib
                .get::<unsafe extern "C" fn(Device, *mut u32) -> i32>(
                    b"nvmlDeviceGetUtilizationRates",
                )
                .is_ok_and(|f| f(self.device, util.as_mut_ptr()) == 0);
            let ok = self
                .lib
                .get::<unsafe extern "C" fn(Device, u32, *mut u32) -> i32>(
                    b"nvmlDeviceGetTemperature",
                )
                .is_ok_and(|f| f(self.device, 0, &mut temp) == 0);
            [
                load.then_some(util[0] as f64),
                ok.then_some(temp as f64),
                self.scalar(b"nvmlDeviceGetPowerUsage")
                    .map(|x| x as f64 / 1000.),
                used,
                total,
            ]
        }
    }
    /// None means unsupported. A temporary failure must not trigger pmon.
    pub fn processes(&mut self, seconds: f64) -> Option<Vec<Load>> {
        let since = chrono::Utc::now()
            .timestamp_micros()
            .saturating_sub((seconds * 1e6) as i64) as u64;
        let query = unsafe {
            self.lib
                .get::<unsafe extern "C" fn(Device, *mut Record, *mut u32, u64) -> i32>(
                    b"nvmlDeviceGetProcessUtilization",
                )
                .ok()?
        };
        for attempt in 0..2 {
            let mut n = self.buffer.len() as u32;
            let status = unsafe { query(self.device, self.buffer.as_mut_ptr(), &mut n, since) };
            match status {
                0 => {
                    return Some(average(&self.buffer[..n as usize]));
                }
                3 | 13 => return None,
                7 if attempt == 0 && n <= 65536 => {
                    self.buffer.resize(n as usize, Record::default())
                }
                _ => break,
            }
        }
        Some(Vec::new())
    }
}

// A renderer can finish before the last driver record of the interval.
fn average(records: &[Record]) -> Vec<Load> {
    let mut totals = std::collections::HashMap::new();
    for r in records {
        let (_, sm, work) = load(r.pid, r.sm, r.encoder, r.decoder);
        let e = totals.entry(r.pid).or_insert((0., 0., 0.));
        e.0 += sm;
        e.1 += work;
        e.2 += 1.;
    }
    totals
        .into_iter()
        .map(|(pid, (sm, work, n))| (pid, sm / n, work / n))
        .collect()
}

#[test]
fn gpu_bursts_and_video() {
    assert_eq!(load(7, u32::MAX, 0, 20), (7, 0., 20.));
    assert_eq!(load(7, 50, 80, u32::MAX), (7, 50., 80.));
    assert_eq!(
        average(&[
            Record {
                sm: 80,
                ..Record::default()
            },
            Record::default()
        ]),
        vec![(0, 40., 40.)]
    );
}

#[test]
fn shared_graphics_compute_pid_counts_once() {
    let mut out = Allocations::new();
    let row = |pid, used| ProcessInfo {
        pid,
        used,
        ..Default::default()
    };
    collect_memory(&mut out, &[row(1, 100), row(2, 200), row(3, u64::MAX)]);
    collect_memory(&mut out, &[row(2, 200), row(4, 300)]);
    assert_eq!(out, Allocations::from([(1, 100), (2, 200), (4, 300)]));
}
