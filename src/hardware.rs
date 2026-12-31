use super::*;
use crate::nvidia::Nvidia;
pub fn read(p: impl AsRef<Path>) -> String {
    fs::read_to_string(p).unwrap_or_default().trim().to_owned()
}
pub fn files(p: impl AsRef<Path>) -> Vec<PathBuf> {
    let mut r: Vec<_> = fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    r.sort();
    r
}
fn name(p: &Path) -> &str {
    p.file_name().and_then(|n| n.to_str()).unwrap_or("")
}
fn names(ps: &[PathBuf]) -> Vec<&str> {
    ps.iter().map(|p| name(p)).collect()
}
fn number(p: impl AsRef<Path>) -> Num {
    read(p).parse::<u64>().ok().map(|x| x as f64)
}
fn temp(p: Option<&PathBuf>) -> Num {
    number(p?).map(|v| v / 1000.).filter(|&v| v < 150.)
}
fn inputs(p: &Path) -> Vec<PathBuf> {
    files(p)
        .into_iter()
        .filter(|x| name(x).starts_with("temp") && name(x).ends_with("_input"))
        .collect()
}
fn label(p: &Path) -> String {
    read(p.with_file_name(name(p).replace("_input", "_label")))
}
fn sensor(p: &Path) -> Option<PathBuf> {
    let a = inputs(p);
    a.iter()
        .find(|x| {
            let s = label(x);
            ["Package id", "Tctl", "Composite", "edge"]
                .iter()
                .any(|k| s.starts_with(k))
        })
        .or(a.first())
        .cloned()
}
fn vendor(p: &Path) -> &'static str {
    match read(p.join("device/vendor")).as_str() {
        "0x10de" => "NVIDIA",
        "0x1002" => "AMD",
        "0x8086" => "Intel",
        _ => "Other",
    }
}
pub fn monotonic() -> f64 {
    unsafe {
        let mut t = std::mem::zeroed();
        libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t);
        t.tv_sec as f64 + t.tv_nsec as f64 * 1e-9
    }
}
fn package() -> Num {
    parse_package(&read("/run/activity-power/sample"), monotonic())
}
fn parse_package(s: &str, now: f64) -> Num {
    let mut it = s.split_whitespace();
    let age = now - it.next()?.parse::<f64>().ok()?;
    it.next()?
        .parse()
        .ok()
        .filter(|w| (0.0..3.).contains(&age) && (0.0..10000.).contains(w))
}
pub fn command(seconds: &str, args: &[&str]) -> Option<String> {
    use std::process::{Command, Stdio};
    let out = Command::new("timeout")
        .args(["-k", "0.1", seconds])
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}
fn has(binary: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|p| p.join(binary).is_file()))
}
fn drm_cards(root: &Path) -> Vec<PathBuf> {
    let mut cards = files(root.join("class/drm"));
    cards.retain(|p| {
        name(p)
            .strip_prefix("card")
            .is_some_and(|s| s.parse::<u32>().is_ok())
    });
    cards
}
fn gpu_priority(vendor: &str) -> u8 {
    match vendor {
        "NVIDIA" => 0,
        "AMD" => 1,
        "Intel" => 2,
        _ => 3,
    }
}
fn active_gpu(cards: &[PathBuf]) -> Option<PathBuf> {
    cards
        .iter()
        .filter(|p| read(p.join("device/power/runtime_status")) != "suspended")
        .min_by_key(|p| gpu_priority(vendor(p)))
        .cloned()
}
pub struct Hardware {
    pub info: Value,
    pub model: String,
    pub vendor: &'static str,
    pub mem_total: f64,
    disk: Option<PathBuf>,
    net: Vec<PathBuf>,
    battery: Option<PathBuf>,
    card: Option<PathBuf>,
    monitor: Option<PathBuf>,
    cpu: Option<PathBuf>,
    wifi: Option<PathBuf>,
    storage: Option<PathBuf>,
    graphics: Option<PathBuf>,
    ram: Vec<PathBuf>,
    nv: Option<Nvidia>,
    smi: Option<String>,
    busy: Option<(f64, f64)>,
}
pub struct Counters {
    pub time: f64,
    pub ticks: f64,
    idle: f64,
    io: [Num; 5],
}
impl Hardware {
    pub fn discover(cfg: &Value, root: &Path) -> Self {
        let choice = |k: &str| cfg[k].as_str().unwrap_or("auto");
        let select = |ps: &[PathBuf], k: &str| {
            ps.iter()
                .find(|p| choice(k) != "off" && (choice(k) == "auto" || choice(k) == name(p)))
                .cloned()
        };
        let mut disks = files(root.join("block"));
        disks.retain(|d| d.join("device").exists());
        disks.sort_by_key(|d| {
            (
                read(d.join("removable")) == "1",
                !name(d).starts_with("nvme"),
            )
        });
        let disk = select(&disks, "disk");
        let devices = files(root.join("class/net"));
        let net: Vec<_> = devices
            .iter()
            .filter(|d| match choice("network") {
                "off" => false,
                "auto" => d.join("device").exists(),
                k => name(d) == k,
            })
            .cloned()
            .collect();
        let mut bats = files(root.join("class/power_supply"));
        bats.retain(|d| read(d.join("type")) == "Battery");
        let available_bats = json!(names(&bats));
        bats.retain(|d| read(d.join("scope")) != "Device");
        let battery = select(&bats, "battery");
        let hw: Vec<_> = files(root.join("class/hwmon"))
            .into_iter()
            .map(|p| (read(p.join("name")), p))
            .collect();
        let find = |prefix: &[&str]| {
            prefix.iter().find_map(|k| {
                hw.iter()
                    .filter(|(n, _)| n.starts_with(k))
                    .find_map(|(_, p)| sensor(p))
            })
        };
        let cpu = find(&["coretemp", "k10temp", "zenpower", "cpu_thermal", "acpitz"]);
        let wifi = find(&["iwlwifi", "ath", "mt76"]);
        let mut ram = Vec::new();
        for (n, p) in &hw {
            for input in inputs(p) {
                let l = label(&input).to_ascii_uppercase();
                if matches!(n.as_str(), "spd5118" | "jc42")
                    || ["DIMM", "DRAM", "RAM"].iter().any(|k| {
                        l.strip_prefix(k).is_some_and(|s| {
                            !s.trim_start_matches(|c: char| c.is_ascii_digit())
                                .starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                        })
                    })
                {
                    ram.push(input)
                }
            }
        }
        let storage = disk.as_ref().and_then(|d| {
            let target = d.join("device").canonicalize().ok()?;
            let controller = name(d)
                .strip_prefix("nvme")
                .and_then(|s| s.split_once('n'))
                .map(|(i, _)| format!("nvme{i}"));
            hw.iter().find_map(|(n, p)| {
                let real = p.canonicalize().ok()?;
                if real.starts_with(&target)
                    || (n == "nvme"
                        && controller
                            .as_ref()
                            .is_some_and(|c| real.iter().any(|x| x == c.as_str())))
                {
                    sensor(p)
                } else {
                    None
                }
            })
        });
        let cards = drm_cards(root);
        let available = json!({"gpu":names(&cards),"network":names(&devices),"disk":names(&disks),"battery":available_bats});
        let card = if choice("gpu") == "auto" {
            active_gpu(&cards)
        } else {
            select(&cards, "gpu")
        };
        let vendor = card.as_deref().map(vendor).unwrap_or("");
        let monitor = card.as_ref().and_then(|p| {
            files(p.join("device/hwmon"))
                .into_iter()
                .find(|d| name(d).starts_with("hwmon"))
        });
        let graphics = monitor.as_deref().and_then(sensor);
        let address = card.as_ref().filter(|_| vendor == "NVIDIA").and_then(|p| {
            read(p.join("device/uevent"))
                .lines()
                .find_map(|l| l.strip_prefix("PCI_SLOT_NAME=").map(String::from))
        });
        let nv = address.as_deref().and_then(Nvidia::open);
        let smi = address.filter(|_| has("nvidia-smi"));
        let model = nv
            .as_ref()
            .map(|n| n.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| vendor.into());
        let backend = if nv.is_some() {
            Some("nvml")
        } else if smi.is_some() {
            Some("nvidia-smi")
        } else {
            card.as_ref().map(|_| "sysfs")
        };
        let gpu_source = graphics.as_ref().map_or_else(
            || json!(backend.filter(|b| *b != "sysfs")),
            |path| json!(path),
        );
        let info = json!({
            "available": available,
            "selected": {
                "gpu": card.as_deref().map(name), "network": names(&net),
                "disk": disk.as_deref().map(name), "battery": battery.as_deref().map(name)
            },
            "vendor": card.as_ref().map(|_| vendor),
            "model": card.as_ref().map(|_| &model),
            "gpu_backend": backend,
            "package_reader": package().is_some(),
            "temperatures": {"cpu": cpu, "wifi": wifi, "disk": storage, "gpu": gpu_source}
        });
        Self {
            info,
            model,
            vendor,
            mem_total: memory().0,
            disk,
            net,
            battery,
            card,
            monitor,
            cpu,
            wifi,
            storage,
            graphics,
            ram,
            nv,
            smi,
            busy: None,
        }
    }
    // A discrete card may be asleep or still registering during login.
    // Keep disk/network counter sources and the existing chart history intact.
    pub fn refresh_gpu(&mut self, cfg: &Value, root: &Path) -> bool {
        if cfg["gpu"].as_str().unwrap_or("auto") != "auto" || self.vendor == "NVIDIA" {
            return false;
        }
        let Some(card) = active_gpu(&drm_cards(root)) else {
            return false;
        };
        if self.card.is_some() && gpu_priority(vendor(&card)) >= gpu_priority(self.vendor) {
            return false;
        }
        let mut next = Self::discover(cfg, root);
        if next.card.as_ref() != Some(&card) || next.gpu().iter().all(Option::is_none) {
            return false;
        }
        for key in ["vendor", "model", "gpu_backend"] {
            self.info[key] = next.info[key].take();
        }
        self.info["selected"]["gpu"] = next.info["selected"]["gpu"].take();
        self.info["available"]["gpu"] = next.info["available"]["gpu"].take();
        self.info["temperatures"]["gpu"] = next.info["temperatures"]["gpu"].take();
        self.model = next.model;
        self.vendor = next.vendor;
        self.card = next.card;
        self.monitor = next.monitor;
        self.graphics = next.graphics;
        self.nv = next.nv;
        self.smi = next.smi;
        self.busy = next.busy;
        true
    }
    pub fn gpu(&mut self) -> [Num; 5] {
        let Some(card) = &self.card else {
            return [None; 5];
        };
        if let Some(nv) = &self.nv {
            return nv.sample();
        }
        if let Some(a) = &self.smi
            && let Some(s) = command(
                "0.6",
                &[
                    "nvidia-smi",
                    "-i",
                    a,
                    "--query-gpu=utilization.gpu,temperature.gpu,power.draw,memory.used,memory.total",
                    "--format=csv,noheader,nounits",
                ],
            )
        {
            let mut it = s.split(',');
            return std::array::from_fn(|i| {
                it.next()?
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite() && *v >= 0.)
                    .map(|x| if i >= 3 { x * 1048576. } else { x })
            });
        }
        let mut load = number(card.join("device/gpu_busy_percent"));
        if load.is_none()
            && self.vendor == "Intel"
            && let Some(b) = number(card.join("engine/rcs0/busy"))
        {
            let now = monotonic();
            if let Some((t, last)) = self.busy.replace((now, b))
                && b >= last
            {
                load = Some(((b - last) * 1e-7 / (now - t).max(1e-9)).min(100.))
            }
        }
        let w = self
            .monitor
            .as_ref()
            .and_then(|p| {
                ["power1_average", "power1_input"]
                    .iter()
                    .find_map(|k| number(p.join(k)))
            })
            .map(|v| v / 1e6);
        let vram = |key| {
            (self.vendor == "AMD")
                .then(|| number(card.join(key)))
                .flatten()
        };
        [
            load,
            temp(self.graphics.as_ref()),
            w,
            vram("device/mem_info_vram_used"),
            vram("device/mem_info_vram_total"),
        ]
    }
    pub fn loads(
        &mut self,
        seconds: f64,
        memory: bool,
    ) -> (Vec<nvidia::Load>, Option<nvidia::Allocations>) {
        let allocations = if memory {
            self.nv.as_mut().and_then(Nvidia::allocations)
        } else {
            None
        };
        if let Some(nv) = self.nv.as_mut()
            && let Some(v) = nv.processes(seconds)
        {
            return (v, allocations);
        }
        let Some(addr) = &self.smi else {
            return (vec![], allocations);
        };
        let idx = self
            .nv
            .as_ref()
            .and_then(|n| n.index)
            .map(|i| i.to_string())
            .or_else(|| {
                command(
                    "0.45",
                    &[
                        "nvidia-smi",
                        "-i",
                        addr,
                        "--query-gpu=index",
                        "--format=csv,noheader",
                    ],
                )
            });
        let Some(i) = idx else {
            return (vec![], allocations);
        };
        let mode = if memory && allocations.is_none() {
            "um"
        } else {
            "u"
        };
        let report = command(
            "0.45",
            &["nvidia-smi", "pmon", "-i", &i, "-s", mode, "-c", "1"],
        )
        .unwrap_or_default();
        let mut allocations = allocations;
        let mut fb = None;
        let mut loads = vec![];
        for line in report.lines() {
            if let Some(header) = line.strip_prefix('#') {
                if let Some(pos) = header.split_whitespace().position(|v| v == "fb") {
                    fb = Some(pos);
                    allocations.get_or_insert_default();
                }
                continue;
            }
            let mut f = line.split_whitespace();
            let Some(pid) = f.nth(1).and_then(|v| v.parse().ok()) else {
                continue;
            };
            let sm = f.nth(1).and_then(|v| v.parse().ok()).unwrap_or(0);
            let enc = f.nth(1).and_then(|v| v.parse().ok()).unwrap_or(0);
            let dec = f.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            loads.push(nvidia::load(pid, sm, enc, dec));
            if let Some(pos) = fb
                && let Some(mib) = line
                    .split_whitespace()
                    .nth(pos)
                    .and_then(|v| v.parse::<u64>().ok())
                && mib > 0
            {
                allocations
                    .get_or_insert_default()
                    .insert(pid, mib.saturating_mul(1048576));
            }
        }
        (loads, allocations)
    }
    pub fn counters(&self) -> Counters {
        let s = read("/proc/stat");
        let cpu: Vec<f64> = s
            .split_whitespace()
            .skip(1)
            .take(8)
            .filter_map(|x| x.parse().ok())
            .collect();
        let disk = self
            .disk
            .as_ref()
            .map(|d| read(d.join("stat")))
            .unwrap_or_default();
        let stat = |k| disk.split_whitespace().nth(k)?.parse().ok();
        let net = |key: &str| {
            if self.net.is_empty() {
                None
            } else {
                self.net.iter().map(|d| number(d.join(key))).sum()
            }
        };
        let io = [
            stat(9),
            stat(2),
            stat(6),
            net("statistics/rx_bytes"),
            net("statistics/tx_bytes"),
        ];
        Counters {
            time: monotonic(),
            ticks: cpu.iter().sum(),
            idle: cpu.iter().skip(3).take(2).sum(),
            io,
        }
    }
    pub fn sample(&mut self, a: &Counters, b: &Counters) -> Values {
        let dt = (b.time - a.time).max(0.001);
        let delta = |i: usize| {
            let x = b.io[i]? - a.io[i]?;
            (x >= 0.).then_some(x / dt)
        };
        let cpu = (b.ticks > a.ticks)
            .then(|| 100. * (1. - (b.idle - a.idle) / (b.ticks - a.ticks)).clamp(0., 1.));
        let [load, gt, board, used, total] = self.gpu();
        let (used, total) = match (used, total) {
            (Some(u), Some(t)) if t > 0. && u <= t => (Some(u), Some(t)),
            _ => (None, None),
        };
        let package = package();
        let platform = self.battery.as_ref().and_then(|p| {
            if read(p.join("status")) != "Discharging" {
                return None;
            }
            number(p.join("power_now"))
                .filter(|w| *w > 0.)
                .map(|w| w / 1e6)
                .or_else(|| {
                    Some(number(p.join("current_now"))? * number(p.join("voltage_now"))? / 1e12)
                        .filter(|w| *w > 0.)
                })
        });
        let sum = match (package, board) {
            (Some(p), Some(g)) => Some(p + g),
            _ => package.or(board),
        };
        let other = platform
            .zip(package.zip(board))
            .map(|(w, (p, g))| w - p - g)
            .filter(|v| *v >= 0.);
        let disk = |i| delta(i).map(|v| v * 512e-6);
        let net = |i| delta(i).map(|v| v / 1e6);
        [
            cpu,
            load,
            memory().1,
            disk(1),
            net(3),
            temp(self.cpu.as_ref()),
            gt,
            temp(self.storage.as_ref()),
            temp(self.wifi.as_ref()),
            disk(2),
            net(4),
            delta(0).map(|x| (x / 10.).min(100.)),
            platform.or(sum),
            package,
            board,
            other,
            platform,
            self.ram
                .iter()
                .filter_map(|p| temp(Some(p)))
                .reduce(f64::max),
            used,
            total,
        ]
    }
}
fn memory() -> (f64, Num) {
    let s = read("/proc/meminfo");
    let get = |k: &str| {
        s.lines()
            .find_map(|l| l.strip_prefix(k))?
            .split_whitespace()
            .next()?
            .parse::<f64>()
            .ok()
    };
    let total = get("MemTotal:").unwrap_or(0.);
    (
        total * 1024.,
        get("MemAvailable:")
            .filter(|_| total > 0.)
            .map(|x| 100. * (1. - x / total)),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    fn setup(root: &Path, entries: &[(&str, &str)]) {
        for (p, v) in entries {
            let file = root.join(p);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, v).unwrap()
        }
    }
    #[test]
    fn missing() {
        let d = tempfile::tempdir().unwrap();
        let mut h = Hardware::discover(&json!({}), d.path());
        assert_eq!(h.gpu(), [None; 5]);
        assert_eq!(h.counters().io, [None; 5]);
        assert_eq!(parse_package("1 30 -", 4.), None);
        assert_eq!(parse_package("1 30 -", 2.), Some(30.))
    }
    #[test]
    fn amd_battery_ram() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        setup(
            p,
            &[
                ("class/drm/card0/device/vendor", "0x1002"),
                ("class/drm/card0/device/gpu_busy_percent", "42"),
                ("class/drm/card0/device/mem_info_vram_used", "3000000000"),
                ("class/drm/card0/device/mem_info_vram_total", "8000000000"),
                ("class/drm/card0/device/hwmon/hwmon9/temp1_input", "43000"),
                (
                    "class/drm/card0/device/hwmon/hwmon9/power1_average",
                    "12300000",
                ),
                ("class/hwmon/hwmon0/name", "acpitz"),
                ("class/hwmon/hwmon0/temp1_input", "80000"),
                ("class/hwmon/hwmon1/name", "k10temp"),
                ("class/hwmon/hwmon1/temp1_input", "65000"),
                ("class/power_supply/BAT0/type", "Battery"),
                ("class/power_supply/BAT0/status", "Discharging"),
                ("class/power_supply/BAT0/power_now", "37000000"),
                ("block/sda/device/model", "Example"),
                ("class/hwmon/hwmon2/name", "spd5118"),
                ("class/hwmon/hwmon2/temp1_input", "43000"),
                ("class/hwmon/hwmon3/name", "jc42"),
                ("class/hwmon/hwmon3/temp1_input", "45500"),
                ("class/hwmon/hwmon4/temp1_label", "GPU Memory"),
                ("class/hwmon/hwmon4/temp1_input", "83000"),
            ],
        );
        let mut h = Hardware::discover(&json!({}), p);
        assert_eq!(
            h.gpu(),
            [Some(42.), Some(43.), Some(12.3), Some(3e9), Some(8e9)]
        );
        assert_eq!(h.info["selected"]["disk"], "sda");
        assert_eq!(temp(h.cpu.as_ref()), Some(65.));
        let a = h.counters();
        let b = h.counters();
        let v = h.sample(&a, &b);
        assert_eq!(v[16], Some(37.));
        assert_eq!(v[17], Some(45.5));
        setup(p, &[("class/hwmon/hwmon3/temp1_input", "invalid")]);
        assert_eq!(h.sample(&a, &b)[17], Some(43.));
        assert!(Hardware::discover(&json!({"gpu":"off"}), p).card.is_none())
    }
    #[test]
    fn sleeping_nvidia() {
        let d = tempfile::tempdir().unwrap();
        setup(
            d.path(),
            &[
                ("class/drm/card0/device/vendor", "0x8086"),
                ("class/drm/card1/device/vendor", "0x10de"),
                ("class/drm/card1/device/power/runtime_status", "suspended"),
                ("class/drm/card0/engine/rcs0/busy", "0"),
            ],
        );
        let mut h = Hardware::discover(&json!({}), d.path());
        assert_eq!(h.vendor, "Intel");
        assert_eq!(h.gpu()[0], None);
        assert_eq!(h.gpu()[0], Some(0.));
        let root = d.path();
        assert!(!h.refresh_gpu(&json!({}), root));
        setup(
            root,
            &[("class/drm/card1/device/power/runtime_status", "active")],
        );
        assert!(!h.refresh_gpu(&json!({}), root));
        setup(root, &[("class/drm/card1/device/gpu_busy_percent", "37")]);
        for choice in ["off", "card0"] {
            let cfg = json!({"gpu":choice});
            let mut fixed = Hardware::discover(&cfg, root);
            assert!(!fixed.refresh_gpu(&cfg, root));
        }
        assert!(h.refresh_gpu(&json!({}), root));
        assert_eq!(h.info["selected"]["gpu"], "card1");
        assert_eq!(h.model, "NVIDIA");
        assert_eq!(h.gpu()[0], Some(37.));
        assert!(!h.refresh_gpu(&json!({}), root));
    }
}
