use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::state::AppState;
use crate::window::MAIN_WINDOW;

pub const SYSTEM_STATS_EVENT: &str = "system-stats";

const TICK: Duration = Duration::from_secs(2);
const PROCESS_EVERY_TICKS: u32 = 3;
const DISK_EVERY_TICKS: u32 = 30;
const TOP_PROCESS_COUNT: usize = 5;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemStats {
    pub cpu_percent: Option<f64>,
    pub memory: Option<MemoryUsage>,
    pub net_rx_bytes_per_sec: Option<f64>,
    pub net_tx_bytes_per_sec: Option<f64>,
    pub disk: Option<DiskUsage>,
    pub top_processes: Vec<ProcessUsage>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryUsage {
    pub used_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskUsage {
    pub mount: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessUsage {
    pub name: String,
    pub instances: u32,
    // Share of total machine capacity, so all processes sum to at most 100.
    pub cpu_percent: f64,
    pub mem_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuTimes {
    pub idle: u64,
    pub total: u64,
}

pub type ProcessKey = (u32, u64);

#[derive(Debug, Clone)]
pub struct ProcessSample {
    pub key: ProcessKey,
    pub name: String,
    pub cpu_time: u64,
    pub working_set: u64,
}

pub type InterfaceOctets = HashMap<u64, (u64, u64)>;

pub fn spawn(app: AppHandle) {
    let result = std::thread::Builder::new()
        .name("sysmon".into())
        .spawn(move || run(&app));
    if let Err(e) = result {
        log::warn!("system monitor not started: {e}");
    }
}

fn run(app: &AppHandle) {
    let mut sampler = Sampler::default();
    let mut stats = SystemStats::default();
    let mut tick: u32 = 0;
    loop {
        std::thread::sleep(TICK);
        if !should_sample(app) {
            sampler = Sampler::default();
            stats = SystemStats::default();
            tick = 0;
            continue;
        }
        stats.cpu_percent = sampler.cpu_percent();
        stats.memory = imp::memory();
        let rates = sampler.network_rates();
        stats.net_rx_bytes_per_sec = rates.map(|(rx, _)| rx);
        stats.net_tx_bytes_per_sec = rates.map(|(_, tx)| tx);
        if tick % PROCESS_EVERY_TICKS == 0 || stats.top_processes.is_empty() {
            if let Some(top) = sampler.top_processes(TOP_PROCESS_COUNT) {
                stats.top_processes = top;
            }
        }
        if tick % DISK_EVERY_TICKS == 0 || stats.disk.is_none() {
            stats.disk = imp::system_disk();
        }
        tick = tick.wrapping_add(1);
        // Hold back until the delta baselines exist so a resumed panel never flashes placeholders.
        if stats.top_processes.is_empty() {
            continue;
        }
        if let Err(e) = app.emit_to(MAIN_WINDOW, SYSTEM_STATS_EVENT, &stats) {
            log::warn!("emit {SYSTEM_STATS_EVENT} failed: {e}");
        }
    }
}

fn should_sample(app: &AppHandle) -> bool {
    let enabled = app
        .state::<AppState>()
        .config
        .read()
        .expect("config lock")
        .settings
        .show_system_stats;
    enabled
        && app
            .get_webview_window(MAIN_WINDOW)
            .is_some_and(|w| w.is_visible().unwrap_or(false))
}

#[derive(Default)]
struct Sampler {
    cpu_prev: Option<CpuTimes>,
    net_prev: Option<(Instant, InterfaceOctets)>,
    proc_prev: Option<(u64, HashMap<ProcessKey, u64>)>,
}

impl Sampler {
    fn cpu_percent(&mut self) -> Option<f64> {
        let now = imp::system_times()?;
        let prev = self.cpu_prev.replace(now)?;
        busy_percent(prev, now)
    }

    fn network_rates(&mut self) -> Option<(f64, f64)> {
        let now = imp::interface_octets()?;
        let at = Instant::now();
        let (then, prev) = self.net_prev.replace((at, now.clone()))?;
        network_rates(&prev, &now, at.duration_since(then).as_secs_f64())
    }

    fn top_processes(&mut self, limit: usize) -> Option<Vec<ProcessUsage>> {
        let system_total = imp::system_times()?.total;
        let samples = imp::process_samples()?;
        let baseline = samples.iter().map(|s| (s.key, s.cpu_time)).collect();
        let (prev_total, prev) = self.proc_prev.replace((system_total, baseline))?;
        let elapsed = system_total.checked_sub(prev_total).filter(|d| *d > 0)?;
        Some(rank_processes(samples, &prev, elapsed, limit))
    }
}

pub fn busy_percent(prev: CpuTimes, now: CpuTimes) -> Option<f64> {
    let total = now.total.checked_sub(prev.total).filter(|d| *d > 0)?;
    let idle = now.idle.checked_sub(prev.idle)?;
    Some((1.0 - idle as f64 / total as f64).clamp(0.0, 1.0) * 100.0)
}

pub fn network_rates(
    prev: &InterfaceOctets,
    now: &InterfaceOctets,
    elapsed_secs: f64,
) -> Option<(f64, f64)> {
    if elapsed_secs <= 0.0 {
        return None;
    }
    let (mut rx, mut tx) = (0u64, 0u64);
    for (luid, (now_rx, now_tx)) in now {
        if let Some((prev_rx, prev_tx)) = prev.get(luid) {
            rx += now_rx.saturating_sub(*prev_rx);
            tx += now_tx.saturating_sub(*prev_tx);
        }
    }
    Some((rx as f64 / elapsed_secs, tx as f64 / elapsed_secs))
}

pub fn rank_processes(
    samples: Vec<ProcessSample>,
    prev: &HashMap<ProcessKey, u64>,
    elapsed_system_time: u64,
    limit: usize,
) -> Vec<ProcessUsage> {
    let mut by_name: HashMap<String, ProcessUsage> = HashMap::new();
    for sample in samples {
        let delta = prev
            .get(&sample.key)
            .map_or(0, |p| sample.cpu_time.saturating_sub(*p));
        let entry = by_name
            .entry(sample.name)
            .or_insert_with_key(|name| ProcessUsage {
                name: name.clone(),
                instances: 0,
                cpu_percent: 0.0,
                mem_bytes: 0,
            });
        entry.instances += 1;
        entry.cpu_percent += delta as f64 / elapsed_system_time as f64 * 100.0;
        entry.mem_bytes += sample.working_set;
    }
    let mut top: Vec<ProcessUsage> = by_name.into_values().collect();
    top.sort_by(|a, b| {
        b.cpu_percent
            .total_cmp(&a.cpu_percent)
            .then(b.mem_bytes.cmp(&a.mem_bytes))
    });
    top.truncate(limit);
    top
}

#[cfg(windows)]
mod imp {
    use std::collections::HashMap;

    use windows::core::HSTRING;
    use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
    use windows::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
    };
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows::Win32::System::Threading::{
        GetProcessTimes, GetSystemTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    use super::{CpuTimes, DiskUsage, InterfaceOctets, MemoryUsage, ProcessSample};

    const HARDWARE_INTERFACE: u8 = 0b01;
    const FILTER_INTERFACE: u8 = 0b10;

    fn filetime(ft: FILETIME) -> u64 {
        (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
    }

    pub fn system_times() -> Option<CpuTimes> {
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
        Some(CpuTimes {
            idle: filetime(idle),
            total: filetime(kernel) + filetime(user),
        })
    }

    pub fn memory() -> Option<MemoryUsage> {
        let mut status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
        Some(MemoryUsage {
            used_bytes: status.ullTotalPhys.saturating_sub(status.ullAvailPhys),
            total_bytes: status.ullTotalPhys,
        })
    }

    pub fn interface_octets() -> Option<InterfaceOctets> {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if unsafe { GetIfTable2(&mut table) }.is_err() || table.is_null() {
            return None;
        }
        let rows = unsafe {
            std::slice::from_raw_parts(
                std::ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>(),
                (*table).NumEntries as usize,
            )
        };
        let mut octets = HashMap::new();
        for row in rows {
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            // Filter-layer and virtual interfaces re-count traffic already seen on the hardware NIC.
            let hardware = flags & HARDWARE_INTERFACE != 0 && flags & FILTER_INTERFACE == 0;
            if hardware && row.OperStatus == IfOperStatusUp {
                let luid = unsafe { row.InterfaceLuid.Value };
                octets.insert(luid, (row.InOctets, row.OutOctets));
            }
        }
        unsafe { FreeMibTable(table as *const _) };
        Some(octets)
    }

    pub fn system_disk() -> Option<DiskUsage> {
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let root = HSTRING::from(format!("{drive}\\"));
        let mut free = 0u64;
        let mut total = 0u64;
        unsafe { GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut total), None) }.ok()?;
        Some(DiskUsage {
            mount: drive,
            free_bytes: free,
            total_bytes: total,
        })
    }

    pub fn process_samples() -> Option<Vec<ProcessSample>> {
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut samples = Vec::new();
        let mut more = unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok();
        while more {
            if let Some(sample) = sample_process(&entry) {
                samples.push(sample);
            }
            more = unsafe { Process32NextW(snapshot, &mut entry) }.is_ok();
        }
        let _ = unsafe { CloseHandle(snapshot) };
        Some(samples)
    }

    fn sample_process(entry: &PROCESSENTRY32W) -> Option<ProcessSample> {
        let handle = unsafe {
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID)
        }
        .ok()?;
        let sample = read_process(handle, entry);
        let _ = unsafe { CloseHandle(handle) };
        sample
    }

    fn read_process(handle: HANDLE, entry: &PROCESSENTRY32W) -> Option<ProcessSample> {
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) }
            .ok()?;
        let mut counters = PROCESS_MEMORY_COUNTERS {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        let working_set = if unsafe { K32GetProcessMemoryInfo(handle, &mut counters, counters.cb) }
            .as_bool()
        {
            counters.WorkingSetSize as u64
        } else {
            0
        };
        let len = entry
            .szExeFile
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(entry.szExeFile.len());
        Some(ProcessSample {
            key: (entry.th32ProcessID, filetime(created)),
            name: String::from_utf16_lossy(&entry.szExeFile[..len]),
            cpu_time: filetime(kernel) + filetime(user),
            working_set,
        })
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{CpuTimes, DiskUsage, InterfaceOctets, MemoryUsage, ProcessSample};

    pub fn system_times() -> Option<CpuTimes> {
        None
    }

    pub fn memory() -> Option<MemoryUsage> {
        None
    }

    pub fn interface_octets() -> Option<InterfaceOctets> {
        None
    }

    pub fn system_disk() -> Option<DiskUsage> {
        None
    }

    pub fn process_samples() -> Option<Vec<ProcessSample>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(pid: u32, name: &str, cpu_time: u64, working_set: u64) -> ProcessSample {
        ProcessSample {
            key: (pid, 1),
            name: name.into(),
            cpu_time,
            working_set,
        }
    }

    #[test]
    fn busy_percent_uses_idle_share_of_total() {
        let prev = CpuTimes { idle: 100, total: 200 };
        let now = CpuTimes { idle: 175, total: 300 };
        assert_eq!(busy_percent(prev, now), Some(25.0));
    }

    #[test]
    fn busy_percent_rejects_stalled_or_rewound_counters() {
        let prev = CpuTimes { idle: 100, total: 200 };
        assert_eq!(busy_percent(prev, prev), None);
        assert_eq!(busy_percent(prev, CpuTimes { idle: 50, total: 100 }), None);
    }

    #[test]
    fn network_rates_only_count_interfaces_present_in_both_samples() {
        let prev = InterfaceOctets::from([(1, (1_000, 500)), (2, (10, 10))]);
        let now = InterfaceOctets::from([(1, (3_000, 1_500)), (3, (9_999_999, 9_999_999))]);
        assert_eq!(network_rates(&prev, &now, 2.0), Some((1_000.0, 500.0)));
    }

    #[test]
    fn network_rates_saturate_rewound_counters() {
        let prev = InterfaceOctets::from([(1, (5_000, 5_000))]);
        let now = InterfaceOctets::from([(1, (100, 6_000))]);
        assert_eq!(network_rates(&prev, &now, 1.0), Some((0.0, 1_000.0)));
        assert_eq!(network_rates(&prev, &now, 0.0), None);
    }

    #[test]
    fn rank_processes_merges_by_name_and_sorts_by_cpu_then_memory() {
        let prev = HashMap::from([((1, 1), 100), ((2, 1), 100), ((3, 1), 0), ((4, 1), 0)]);
        let samples = vec![
            sample(1, "chrome.exe", 300, 10),
            sample(2, "chrome.exe", 200, 20),
            sample(3, "code.exe", 100, 50),
            sample(4, "idle.exe", 0, 900),
            sample(5, "new.exe", 5_000, 1),
        ];
        let top = rank_processes(samples, &prev, 1_000, 3);
        let names: Vec<_> = top.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["chrome.exe", "code.exe", "idle.exe"]);
        assert_eq!(top[0].instances, 2);
        assert_eq!(top[0].cpu_percent, 30.0);
        assert_eq!(top[0].mem_bytes, 30);
    }

    #[test]
    fn rank_processes_ignores_reused_pid_baseline() {
        let prev = HashMap::from([((7, 1), 900)]);
        let samples = vec![ProcessSample {
            key: (7, 2),
            name: "reused.exe".into(),
            cpu_time: 1_000,
            working_set: 0,
        }];
        let top = rank_processes(samples, &prev, 1_000, 5);
        assert_eq!(top[0].cpu_percent, 0.0);
    }

    #[cfg(windows)]
    #[test]
    fn windows_readers_return_live_data() {
        let times = imp::system_times().expect("system times");
        assert!(times.total >= times.idle);
        let memory = imp::memory().expect("memory");
        assert!(memory.total_bytes > 0 && memory.used_bytes <= memory.total_bytes);
        let disk = imp::system_disk().expect("system disk");
        assert!(disk.total_bytes > 0 && disk.free_bytes <= disk.total_bytes);
        assert!(imp::interface_octets().is_some());
        let own = std::process::id();
        let samples = imp::process_samples().expect("process samples");
        assert!(samples.iter().any(|s| s.key.0 == own && s.working_set > 0));
    }
}
