//! Reading the system: everything comes straight from /proc and /sys.

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

fn read(p: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(p).ok()
}

fn read_num<T: std::str::FromStr>(p: impl AsRef<Path>) -> Option<T> {
    read(p)?.trim().parse().ok()
}

// ---------------------------------------------------------------------------------------------
// cpu

#[derive(Clone, Copy, Default)]
struct Ticks {
    busy: u64,
    total: u64,
}

pub struct Cpu {
    prev: Vec<Ticks>,
    pub name: String,
    /// 0..1, all cores
    pub total: f32,
    /// 0..1 per logical core
    pub cores: Vec<f32>,
    pub freq_ghz: Option<f32>,
    pub temp: Option<f32>,
    pub load: [f32; 3],
    pub uptime: f64,
    hwmon: Option<std::path::PathBuf>,
}

fn read_ticks() -> Vec<Ticks> {
    let Some(stat) = read("/proc/stat") else { return vec![] };
    stat.lines()
        .take_while(|l| l.starts_with("cpu"))
        .map(|l| {
            let v: Vec<u64> = l.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
            // user nice system idle iowait irq softirq steal (guest is already in user)
            let total: u64 = v.iter().take(8).sum();
            let idle = v.get(3).copied().unwrap_or(0) + v.get(4).copied().unwrap_or(0);
            Ticks { busy: total - idle, total }
        })
        .collect()
}

/// The CPU package temperature sensor: coretemp's "Package id 0", k10temp's "Tctl", ...
fn find_cpu_temp() -> Option<std::path::PathBuf> {
    let mut best: Option<(u8, std::path::PathBuf)> = None;
    for e in fs::read_dir("/sys/class/hwmon").ok()?.flatten() {
        let dir = e.path();
        let name = read(dir.join("name")).unwrap_or_default();
        let name = name.trim();
        if !["coretemp", "k10temp", "zenpower", "cpu_thermal", "acpitz"].contains(&name) {
            continue;
        }
        for i in 1..32 {
            let input = dir.join(format!("temp{i}_input"));
            if !input.exists() {
                continue;
            }
            let label = read(dir.join(format!("temp{i}_label"))).unwrap_or_default();
            let rank = match (name, label.trim()) {
                (_, "Package id 0" | "Tctl" | "Tdie") => 3,
                ("acpitz", _) => 1,
                _ => 2,
            };
            if best.as_ref().is_none_or(|(r, _)| rank > *r) {
                best = Some((rank, input));
            }
        }
    }
    best.map(|(_, p)| p)
}

impl Cpu {
    pub fn new() -> Cpu {
        let name = read("/proc/cpuinfo")
            .and_then(|c| c.lines().find(|l| l.starts_with("model name")).map(|l| l.split(':').nth(1).unwrap_or("").trim().to_string()))
            .unwrap_or_else(|| "cpu".into());
        let prev = read_ticks();
        let n = prev.len().saturating_sub(1);
        Cpu {
            prev,
            name: tidy_cpu_name(&name),
            total: 0.0,
            cores: vec![0.0; n],
            freq_ghz: None,
            temp: None,
            load: [0.0; 3],
            uptime: 0.0,
            hwmon: find_cpu_temp(),
        }
    }

    pub fn update(&mut self) {
        let now = read_ticks();
        let pct = |a: Ticks, b: Ticks| {
            let dt = b.total.saturating_sub(a.total);
            if dt == 0 { 0.0 } else { b.busy.saturating_sub(a.busy) as f32 / dt as f32 }
        };
        if now.len() == self.prev.len() && !now.is_empty() {
            self.total = pct(self.prev[0], now[0]);
            self.cores = self.prev[1..].iter().zip(&now[1..]).map(|(a, b)| pct(*a, *b)).collect();
        }
        self.prev = now;
        // average of the cores' current clocks
        let mut sum = 0.0;
        let mut n = 0;
        for i in 0..self.cores.len() {
            if let Some(khz) = read_num::<f32>(format!("/sys/devices/system/cpu/cpu{i}/cpufreq/scaling_cur_freq")) {
                sum += khz;
                n += 1;
            }
        }
        self.freq_ghz = (n > 0).then(|| sum / n as f32 / 1e6);
        self.temp = self.hwmon.as_ref().and_then(read_num::<f32>).map(|m| m / 1000.0);
        if let Some(l) = read("/proc/loadavg") {
            let v: Vec<f32> = l.split_whitespace().take(3).filter_map(|x| x.parse().ok()).collect();
            if v.len() == 3 {
                self.load = [v[0], v[1], v[2]];
            }
        }
        self.uptime = read("/proc/uptime").and_then(|u| u.split_whitespace().next()?.parse().ok()).unwrap_or(0.0);
    }
}

/// "12th Gen Intel(R) Core(TM) i5-1245U" → "Intel Core i5-1245U"
fn tidy_cpu_name(s: &str) -> String {
    let mut s = s.replace("(R)", "").replace("(TM)", "").replace(" CPU", "").replace("Processor", "");
    if let Some(i) = s.find(" @ ") {
        s.truncate(i);
    }
    let words: Vec<&str> = s.split_whitespace().filter(|w| !w.ends_with("-Core")).collect();
    let start = words.iter().position(|w| ["Intel", "AMD", "Apple", "Qualcomm"].contains(w)).unwrap_or(0);
    words[start..].join(" ")
}

// ---------------------------------------------------------------------------------------------
// memory

#[derive(Default)]
pub struct Mem {
    /// bytes
    pub total: u64,
    pub used: u64,
    pub available: u64,
    pub cached: u64,
    pub free: u64,
    pub swap_total: u64,
    pub swap_used: u64,
}

impl Mem {
    pub fn update(&mut self) {
        let Some(info) = read("/proc/meminfo") else { return };
        let mut m: HashMap<&str, u64> = HashMap::new();
        for l in info.lines() {
            let mut it = l.split_whitespace();
            if let (Some(k), Some(v)) = (it.next(), it.next()) {
                m.insert(k.trim_end_matches(':'), v.parse::<u64>().unwrap_or(0) * 1024);
            }
        }
        let g = |k: &str| m.get(k).copied().unwrap_or(0);
        self.total = g("MemTotal");
        self.available = g("MemAvailable");
        self.used = self.total.saturating_sub(self.available);
        self.cached = g("Cached") + g("Buffers") + g("SReclaimable");
        self.free = g("MemFree");
        self.swap_total = g("SwapTotal");
        self.swap_used = self.swap_total.saturating_sub(g("SwapFree"));
    }
}

// ---------------------------------------------------------------------------------------------
// network

#[derive(Default)]
pub struct Net {
    pub iface: String,
    /// bytes per second
    pub rx: f64,
    pub tx: f64,
    pub rx_total: u64,
    pub tx_total: u64,
    prev: Option<(u64, u64)>,
}

/// the interface the default route goes out of
fn default_iface() -> Option<String> {
    read("/proc/net/route")?
        .lines()
        .skip(1)
        .find(|l| l.split_whitespace().nth(1) == Some("00000000"))
        .and_then(|l| l.split_whitespace().next().map(String::from))
}

fn net_counters() -> HashMap<String, (u64, u64)> {
    let mut out = HashMap::new();
    for l in read("/proc/net/dev").unwrap_or_default().lines().skip(2) {
        let Some((name, rest)) = l.split_once(':') else { continue };
        let v: Vec<u64> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        if v.len() >= 9 {
            out.insert(name.trim().to_string(), (v[0], v[8]));
        }
    }
    out
}

pub fn interfaces() -> Vec<String> {
    let mut v: Vec<String> = net_counters().into_keys().filter(|n| n != "lo").collect();
    v.sort();
    v
}

impl Net {
    /// `want`: an interface name, or "auto" (the default route's)
    pub fn update(&mut self, want: &str, dt: f64) {
        let counters = net_counters();
        let iface = if want == "auto" {
            default_iface()
                .or_else(|| counters.iter().filter(|(n, _)| *n != "lo").max_by_key(|(_, c)| c.0 + c.1).map(|(n, _)| n.clone()))
                .unwrap_or_default()
        } else {
            want.to_string()
        };
        if iface != self.iface {
            self.iface = iface;
            self.prev = None;
        }
        let Some(&(rx, tx)) = counters.get(&self.iface) else {
            self.rx = 0.0;
            self.tx = 0.0;
            return;
        };
        if let Some((prx, ptx)) = self.prev
            && dt > 0.0
        {
            self.rx = rx.saturating_sub(prx) as f64 / dt;
            self.tx = tx.saturating_sub(ptx) as f64 / dt;
        }
        self.prev = Some((rx, tx));
        self.rx_total = rx;
        self.tx_total = tx;
    }
}

// ---------------------------------------------------------------------------------------------
// disks

pub struct Disk {
    pub mount: String,
    /// the name in /proc/diskstats
    #[allow(dead_code)]
    pub dev: String,
    pub fs: String,
    pub total: u64,
    pub used: u64,
    /// bytes per second
    pub read: f64,
    pub write: f64,
    prev_io: Option<(u64, u64)>,
}

#[derive(Default)]
pub struct Disks {
    pub list: Vec<Disk>,
}

fn statvfs(path: &str) -> Option<(u64, u64)> {
    let c = std::ffi::CString::new(path).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let bs = s.f_frsize as u64;
    let total = s.f_blocks as u64 * bs;
    let free = s.f_bfree as u64 * bs;
    Some((total, total.saturating_sub(free)))
}

/// sectors read and written, per device name in /proc/diskstats
fn disk_io() -> HashMap<String, (u64, u64)> {
    let mut out = HashMap::new();
    for l in read("/proc/diskstats").unwrap_or_default().lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() >= 10 {
            let n = |i: usize| f[i].parse::<u64>().unwrap_or(0);
            out.insert(f[2].to_string(), (n(5) * 512, n(9) * 512));
        }
    }
    out
}

impl Disks {
    pub fn update(&mut self, dt: f64) {
        let io = disk_io();
        let mut seen = vec![];
        for l in read("/proc/mounts").unwrap_or_default().lines() {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 3 || !f[0].starts_with("/dev/") || f[0].starts_with("/dev/loop") || f[2] == "squashfs" {
                continue;
            }
            // /proc/mounts escapes spaces as \040
            let mount = f[1].replace("\\040", " ");
            if seen.iter().any(|(d, _): &(String, String)| d == f[0]) {
                continue;
            }
            seen.push((f[0].to_string(), mount.clone()));
            // /dev/mapper/x → dm-0, for diskstats
            let dev = fs::canonicalize(f[0]).ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
            let Some((total, used)) = statvfs(&mount) else { continue };
            if total == 0 {
                continue;
            }
            let i = match self.list.iter().position(|d| d.mount == mount) {
                Some(i) => i,
                None => {
                    self.list.push(Disk { mount: mount.clone(), dev: dev.clone(), fs: f[2].to_string(), total, used, read: 0.0, write: 0.0, prev_io: None });
                    self.list.len() - 1
                }
            };
            let d = &mut self.list[i];
            d.total = total;
            d.used = used;
            if let Some(&(r, w)) = io.get(&dev) {
                if let Some((pr, pw)) = d.prev_io
                    && dt > 0.0
                {
                    d.read = r.saturating_sub(pr) as f64 / dt;
                    d.write = w.saturating_sub(pw) as f64 / dt;
                }
                d.prev_io = Some((r, w));
            }
        }
        self.list.retain(|d| seen.iter().any(|(_, m)| *m == d.mount));
        // / first, then by mount point
        self.list.sort_by(|a, b| (a.mount != "/", &a.mount).cmp(&(b.mount != "/", &b.mount)));
    }
}

// ---------------------------------------------------------------------------------------------
// battery

#[derive(Default)]
pub struct Battery {
    pub present: bool,
    /// 0..1
    pub level: f32,
    pub charging: bool,
    pub full: bool,
    /// watts, in or out
    pub watts: Option<f32>,
    /// hours to empty (discharging) or full (charging)
    pub hours: Option<f32>,
}

impl Battery {
    pub fn update(&mut self) {
        let dir = fs::read_dir("/sys/class/power_supply").ok().and_then(|d| {
            d.flatten().map(|e| e.path()).find(|p| read(p.join("type")).is_some_and(|t| t.trim() == "Battery") && p.join("capacity").exists())
        });
        let Some(dir) = dir else {
            self.present = false;
            return;
        };
        self.present = true;
        self.level = read_num::<f32>(dir.join("capacity")).unwrap_or(0.0) / 100.0;
        let status = read(dir.join("status")).unwrap_or_default();
        self.charging = status.trim() == "Charging";
        self.full = status.trim() == "Full";
        // µW and µWh, or µA, µV and µAh
        let power = read_num::<f64>(dir.join("power_now")).or_else(|| {
            Some(read_num::<f64>(dir.join("current_now"))? * read_num::<f64>(dir.join("voltage_now"))? / 1e6)
        });
        let energy = |what: &str| {
            read_num::<f64>(dir.join(format!("energy_{what}"))).or_else(|| {
                Some(read_num::<f64>(dir.join(format!("charge_{what}")))? * read_num::<f64>(dir.join("voltage_now"))? / 1e6)
            })
        };
        self.watts = power.filter(|p| *p > 0.0).map(|p| (p / 1e6) as f32);
        self.hours = match (power, energy("now"), energy("full")) {
            (Some(p), Some(now), _) if p > 0.0 && !self.charging && !self.full => Some((now / p) as f32),
            (Some(p), Some(now), Some(full)) if p > 0.0 && self.charging => Some(((full - now).max(0.0) / p) as f32),
            _ => None,
        };
    }
}

// ---------------------------------------------------------------------------------------------
// processes

#[derive(Clone)]
pub struct Proc {
    pub pid: i32,
    pub ppid: i32,
    pub name: String,
    pub cmd: String,
    pub user: String,
    pub state: char,
    pub threads: u32,
    /// fraction of one core
    pub cpu: f32,
    /// bytes resident
    pub mem: u64,
    /// seconds of CPU time used
    pub time: f64,
    /// seconds since boot it started at
    pub start: f64,
    pub kthread: bool,
}

pub struct Procs {
    pub list: Vec<Proc>,
    /// (pid, start ticks) → cpu ticks last time
    prev: HashMap<(i32, u64), u64>,
    cmd_cache: HashMap<(i32, u64), String>,
    users: HashMap<u32, String>,
    tick: f64,
    page: u64,
}

fn users() -> HashMap<u32, String> {
    read("/etc/passwd")
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            Some((f.get(2)?.parse().ok()?, f[0].to_string()))
        })
        .collect()
}

impl Procs {
    pub fn new() -> Procs {
        Procs {
            list: vec![],
            prev: HashMap::new(),
            cmd_cache: HashMap::new(),
            users: users(),
            tick: unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f64,
            page: unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(1) as u64,
        }
    }

    pub fn update(&mut self, dt: f64) {
        let mut list = Vec::with_capacity(self.list.len() + 16);
        let mut now = HashMap::with_capacity(self.prev.len());
        let mut cmds = HashMap::with_capacity(self.cmd_cache.len());
        let Ok(dir) = fs::read_dir("/proc") else { return };
        for e in dir.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) else { continue };
            let path = e.path();
            let Some(stat) = read(path.join("stat")) else { continue };
            // the name is in parentheses and may hold spaces or parentheses itself
            let (Some(open), Some(close)) = (stat.find('('), stat.rfind(')')) else { continue };
            let name = stat[open + 1..close].to_string();
            let f: Vec<&str> = stat[close + 1..].split_whitespace().collect();
            if f.len() < 22 {
                continue;
            }
            let n = |i: usize| f[i].parse::<u64>().unwrap_or(0);
            let ppid = f[1].parse().unwrap_or(0);
            let ticks = n(11) + n(12);
            let start = n(19);
            let key = (pid, start);
            let cpu = match self.prev.get(&key) {
                Some(&p) if dt > 0.0 => ticks.saturating_sub(p) as f64 / self.tick / dt,
                _ => 0.0,
            };
            now.insert(key, ticks);
            let kthread = pid == 2 || ppid == 2;
            let cmd = match self.cmd_cache.get(&key) {
                Some(c) => c.clone(),
                None => {
                    let raw = fs::read(path.join("cmdline")).unwrap_or_default();
                    let s: String = String::from_utf8_lossy(&raw).trim_end_matches('\0').replace('\0', " ");
                    if s.is_empty() { format!("[{name}]") } else { s }
                }
            };
            cmds.insert(key, cmd.clone());
            let uid = e.metadata().map(|m| m.uid()).unwrap_or(0);
            let user = self.users.get(&uid).cloned().unwrap_or_else(|| uid.to_string());
            list.push(Proc {
                pid,
                ppid,
                name,
                cmd,
                user,
                state: f[0].chars().next().unwrap_or('?'),
                threads: n(17) as u32,
                cpu: cpu as f32,
                mem: n(21) * self.page,
                time: ticks as f64 / self.tick,
                start: start as f64 / self.tick,
                kthread,
            });
        }
        self.prev = now;
        self.cmd_cache = cmds;
        self.list = list;
    }
}

/// send `sig` to `pid`; the error, if it didn't go
pub fn signal(pid: i32, sig: i32) -> Result<(), String> {
    if unsafe { libc::kill(pid, sig) } == 0 { Ok(()) } else { Err(std::io::Error::last_os_error().to_string()) }
}

pub fn signal_number(s: &str) -> Option<i32> {
    let s = s.trim().to_ascii_uppercase();
    let s = s.strip_prefix("SIG").unwrap_or(&s);
    Some(match s {
        "HUP" => libc::SIGHUP,
        "INT" => libc::SIGINT,
        "QUIT" => libc::SIGQUIT,
        "KILL" => libc::SIGKILL,
        "USR1" => libc::SIGUSR1,
        "USR2" => libc::SIGUSR2,
        "TERM" => libc::SIGTERM,
        "CONT" => libc::SIGCONT,
        "STOP" => libc::SIGSTOP,
        "TSTP" => libc::SIGTSTP,
        _ => s.parse().ok().filter(|n| (1..=64).contains(n))?,
    })
}

pub fn signal_name(sig: i32) -> String {
    match sig {
        libc::SIGHUP => "HUP".into(),
        libc::SIGINT => "INT".into(),
        libc::SIGQUIT => "QUIT".into(),
        libc::SIGKILL => "KILL".into(),
        libc::SIGUSR1 => "USR1".into(),
        libc::SIGUSR2 => "USR2".into(),
        libc::SIGTERM => "TERM".into(),
        libc::SIGCONT => "CONT".into(),
        libc::SIGSTOP => "STOP".into(),
        libc::SIGTSTP => "TSTP".into(),
        n => n.to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// formatting

/// 1536 → "1.5K", in powers of 1024
pub fn bytes(b: f64) -> String {
    const UNITS: [&str; 6] = ["B", "K", "M", "G", "T", "P"];
    let mut v = b;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{v:.0}{}", UNITS[u])
    } else if v < 10.0 {
        format!("{v:.1}{}", UNITS[u])
    } else {
        format!("{v:.0}{}", UNITS[u])
    }
}

/// 93784 s → "1d 2h"
pub fn duration(secs: f64) -> String {
    let s = secs as u64;
    let (d, h, m) = (s / 86400, s / 3600 % 24, s / 60 % 60);
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}m {}s", s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_units() {
        assert_eq!(tidy_cpu_name("12th Gen Intel(R) Core(TM) i5-1245U"), "Intel Core i5-1245U");
        assert_eq!(tidy_cpu_name("AMD Ryzen 7 5800X 8-Core Processor"), "AMD Ryzen 7 5800X");
        assert_eq!(bytes(512.0), "512B");
        assert_eq!(bytes(1536.0), "1.5K");
        assert_eq!(bytes(3.0 * 1024.0 * 1024.0 * 1024.0), "3.0G");
        assert_eq!(duration(93784.0), "1d 2h");
        assert_eq!(signal_number("sigkill"), Some(libc::SIGKILL));
        assert_eq!(signal_number("15"), Some(15));
        assert_eq!(signal_number("nope"), None);
    }

    #[test]
    fn reads_this_machine() {
        let mut c = Cpu::new();
        std::thread::sleep(std::time::Duration::from_millis(50));
        c.update();
        assert!(!c.cores.is_empty());
        assert!((0.0..=1.0).contains(&c.total));
        let mut m = Mem::default();
        m.update();
        assert!(m.total > 0 && m.used <= m.total);
        let mut p = Procs::new();
        p.update(0.0);
        assert!(p.list.iter().any(|x| x.pid == std::process::id() as i32));
        let mut d = Disks::default();
        d.update(0.0);
        assert!(d.list.iter().all(|d| d.used <= d.total));
    }
}
