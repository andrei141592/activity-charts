use super::*;
use crate::tcp::Traffic;
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::sync::Arc;
use std::time::Instant;
#[derive(Clone, Hash, Eq, PartialEq, Debug)]
pub struct Key {
    pub pid: u32,
    pub name: Arc<str>,
    start: u64,
}
pub struct Counter {
    pub key: Key,
    ticks: u64,
    rss: u64,
    disk: Option<(u64, u64)>,
}
#[cfg(test)]
pub fn test_counter(pid: u32) -> Counter {
    Counter {
        key: Key {
            pid,
            name: "test".into(),
            start: 1,
        },
        ticks: 0,
        rss: 1,
        disk: None,
    }
}
pub type Snapshot = HashMap<u32, Counter>;
pub type Ranking = HashMap<Key, f64>;
pub const VRAM: usize = 6;
const METRIC_COUNT: usize = VRAM + 1;
pub type Metrics = [Option<Ranking>; METRIC_COUNT];
pub fn sorted(m: &Ranking) -> Vec<(&Key, f64)> {
    let mut v: Vec<_> = m.iter().map(|(k, &x)| (k, x)).collect();
    v.sort_unstable_by(|(a, x), (b, y)| {
        y.total_cmp(x)
            .then(a.pid.cmp(&b.pid))
            .then(a.start.cmp(&b.start))
    });
    v
}
fn number(s: &[u8]) -> Option<u64> {
    std::str::from_utf8(s).ok()?.parse().ok()
}
fn read<'a>(p: &Path, b: &'a mut [u8]) -> Option<&'a [u8]> {
    let n = fs::File::open(p).ok()?.read(b).ok()?;
    Some(&b[..n])
}
fn parse(pid: u32, s: &[u8], prev: &Snapshot) -> Option<Counter> {
    let end = s.iter().rposition(|&x| x == b')')?;
    let mut f = s.get(end + 2..)?.split(|&x| x == b' ');
    let ticks = number(f.nth(11)?)? + number(f.next()?)?;
    let start = number(f.nth(6)?)?;
    let rss = number(f.nth(1)?)?;
    if rss == 0 {
        return None;
    }
    let raw = s.get(s.iter().position(|&x| x == b'(')? + 1..end)?;
    let key = if let Some(c) = prev.get(&pid)
        && c.key.start == start
        && c.key.name.as_bytes() == raw
    {
        c.key.clone()
    } else {
        let name: String = raw
            .iter()
            .map(|&x| {
                if (32..127).contains(&x) {
                    x as char
                } else {
                    '?'
                }
            })
            .collect();
        Key {
            pid,
            start,
            name: name.into(),
        }
    };
    Some(Counter {
        key,
        ticks,
        rss,
        disk: None,
    })
}
fn disk(s: &[u8]) -> Option<(u64, u64)> {
    let mut lines = s.split(|&v| v == 10);
    Some((
        number(lines.find_map(|l| l.strip_prefix(b"read_bytes: "))?)?,
        number(lines.find_map(|l| l.strip_prefix(b"write_bytes: "))?)?,
    ))
}
fn browser_helper(path: &Path) -> Option<&'static str> {
    // Electron and Chromium also ship crashpad. Check the installation
    // directory before attributing one of these helpers to Chrome.
    if path.file_name()? != "chrome_crashpad_handler" {
        return None;
    }
    match path.parent()?.file_name()?.to_str()? {
        "chrome" | "google-chrome" => Some("chrome"),
        "chromium" => Some("chromium"),
        _ => None,
    }
}
// Count attempted work, including inaccessible entries and kernel threads.
// Preflight before opening any PID files: an oversized host should cost
// one bounded directory listing per cooldown, never a biased top-N list.
const MAX_PIDS: usize = 1024;
const MAX_ENTRIES: usize = 2048;
const SCAN_TIME: Duration = Duration::from_millis(25);
const RETRY_DELAY: Duration = Duration::from_secs(10);

fn scan(
    root: &Path,
    prev: &Snapshot,
    metric: Option<usize>,
    deadline: Instant,
) -> Option<Snapshot> {
    let mut pids = Vec::with_capacity(prev.len().max(128));
    for (index, file) in fs::read_dir(root).ok()?.enumerate() {
        if index >= MAX_ENTRIES || Instant::now() >= deadline {
            return None;
        }
        let name = file.ok()?.file_name();
        if let Some(pid) = name.to_str().and_then(|s| s.parse::<u32>().ok()) {
            if pids.len() == MAX_PIDS {
                return None;
            }
            pids.push(pid);
        }
    }
    let mut out = Snapshot::with_capacity(prev.len().max(128));
    let mut b = [0; 4096];
    for pid in pids {
        if Instant::now() >= deadline {
            return None;
        }
        let mut path = root.join(pid.to_string());
        path.push("stat");
        if let Some(mut c) = read(&path, &mut b).and_then(|s| parse(pid, s, prev)) {
            if metric.is_none() && c.key.name.as_ref() == "chrome_crashpad" {
                path.set_file_name("exe");
                if let Ok(path) = fs::read_link(&path)
                    && let Some(app) = browser_helper(&path)
                {
                    c.key.name = app.into();
                }
            }
            if matches!(metric, None | Some(3)) {
                path.set_file_name("io");
                c.disk = read(&path, &mut b).and_then(disk);
            }
            out.insert(pid, c);
        }
    }
    (Instant::now() < deadline).then_some(out)
}

// Keep a short, per-device lower envelope. A busy startup must not
// become the idle reference. Until a light sample arrives, reserve
// the unused fraction of the current reading instead.
#[derive(Default)]
struct PowerFloor {
    low: VecDeque<(f64, f64)>,
    previous: Option<(f64, f64)>,
}
impl PowerFloor {
    fn allocate(&mut self, now: f64, watts: Num, usage: Num, loads: &Ranking, out: &mut Ranking) {
        while self.low.front().is_some_and(|(t, _)| now - t >= 120.) {
            self.low.pop_front();
        }
        let Some(w) = watts.filter(|w| *w > 0.) else {
            return;
        };
        let observed = loads.values().sum::<f64>();
        let busy = usage.unwrap_or(observed).max(observed).min(100.);
        // Device watts can lag a falling load by a sample. Leave the
        // unmatched share unassigned instead of billing remaining apps.
        let reference = self
            .previous
            .replace((now, busy))
            .filter(|(t, _)| now - t <= 1.5)
            .map_or(busy, |(_, last)| last.max(busy));
        if reference <= 20. {
            while self.low.back().is_some_and(|(_, x)| *x >= w) {
                self.low.pop_back();
            }
            self.low.push_back((now, w));
        }
        if observed <= 0. {
            return;
        }
        let floor = self.low.front().map_or(w, |&(_, x)| x.min(w));
        let active = w - floor * (1. - busy / 100.);
        // Leave unobserved work unassigned, including restricted PIDs.
        let per_percent = active / reference.max(observed);
        for (k, x) in loads {
            *out.entry(k.clone()).or_default() += x * per_percent;
        }
    }
}
fn gpu_owner<'a>(pid: u32, prev: &'a Snapshot, current: &'a Snapshot) -> Option<&'a Key> {
    match (prev.get(&pid), current.get(&pid)) {
        (Some(a), Some(b)) if a.key.start != b.key.start => None,
        (_, Some(c)) | (Some(c), None) => Some(&c.key),
        _ => None,
    }
}
pub struct Sampler {
    retry_at: Option<Instant>,
    cpu_floor: PowerFloor,
    gpu_floor: PowerFloor,
    prev: Snapshot,
    tcp: Traffic,
    metric: Option<usize>,
    hz: f64,
    page: f64,
}
impl Sampler {
    pub fn start(metric: Option<usize>) -> Self {
        let mut sampler = Self {
            retry_at: None,
            cpu_floor: PowerFloor::default(),
            gpu_floor: PowerFloor::default(),
            prev: Snapshot::new(),
            tcp: Traffic::default(),
            metric,
            hz: unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as f64,
            page: unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as f64,
        };
        if metric != Some(2)
            && let Some(prev) = sampler.scan_at(Path::new("/proc"), Instant::now())
        {
            if matches!(metric, None | Some(4)) {
                sampler.tcp.measure(&prev, hardware::monotonic());
            }
            sampler.prev = prev;
        }
        sampler
    }
    fn scan_at(&mut self, root: &Path, now: Instant) -> Option<Snapshot> {
        if self.retry_at.is_some_and(|t| t > now) {
            return None;
        }
        let current = scan(root, &self.prev, self.metric, now + SCAN_TIME);
        if current.is_none() {
            self.retry_at = Some(now + RETRY_DELAY);
            self.prev = Snapshot::new();
            self.tcp = Traffic::default();
        }
        current
    }
    pub fn sample(
        &mut self,
        hw: &mut Hardware,
        ticks: f64,
        seconds: f64,
        v: &Values,
    ) -> (Metrics, f64) {
        let Some(current) = self.scan_at(Path::new("/proc"), Instant::now()) else {
            return (Metrics::default(), 0.);
        };
        // Re-seed counter deltas after a skipped interval. Never bill a
        // ten-second gap as one second of CPU, disk or network activity.
        if self.retry_at.take().is_some() {
            if matches!(self.metric, None | Some(4)) {
                self.tcp.measure(&current, hardware::monotonic());
            }
            self.prev = current;
            return (Metrics::default(), 0.);
        }
        let mut cpu = Ranking::new();
        let mut mem = Ranking::with_capacity(current.len());
        let mut disk = Ranking::new();
        for (&pid, c) in &current {
            mem.insert(c.key.clone(), c.rss as f64 * self.page);
            let Some(p) = self.prev.get(&pid).filter(|p| p.key == c.key) else {
                continue;
            };
            if c.ticks > p.ticks {
                cpu.insert(
                    c.key.clone(),
                    100. * (c.ticks - p.ticks) as f64 / ticks.max(1.),
                );
            }
            if let (Some((r, w)), Some((a, b))) = (c.disk, p.disk) {
                let n = r.saturating_sub(a) + w.saturating_sub(b);
                if n > 0 {
                    disk.insert(c.key.clone(), n as f64 / seconds / 1e6);
                }
            }
        }
        let network = if matches!(self.metric, None | Some(4)) {
            self.tcp
                .measure(&current, hardware::monotonic())
                .map(|traffic| {
                    traffic
                        .into_iter()
                        .filter(|(_, n)| *n > 0)
                        .map(|(id, n)| (current[&id].key.clone(), n as f64 / seconds / 1e6))
                        .collect()
                })
        } else {
            None
        };
        let mut gpu = Ranking::new();
        let mut gpu_work = Ranking::new();
        let mut vram = None;
        if matches!(self.metric, None | Some(1 | 5)) {
            let (loads, allocations) = hw.loads(seconds, self.metric.is_none() && v[19].is_some());
            vram = allocations.map(|rows| {
                rows.into_iter()
                    .filter_map(|(pid, bytes)| {
                        let c = current.get(&pid)?;
                        Some((c.key.clone(), bytes as f64))
                    })
                    .collect()
            });
            for (pid, sm, work) in loads {
                if let Some(k) = gpu_owner(pid, &self.prev, &current) {
                    if sm > 0. {
                        gpu.insert(k.clone(), sm);
                    }
                    if work > 0. {
                        gpu_work.insert(k.clone(), work);
                    }
                }
            }
        }
        let mut power = Ranking::new();
        let now = hardware::monotonic();
        self.cpu_floor.allocate(now, v[13], v[0], &cpu, &mut power);
        self.gpu_floor
            .allocate(now, v[14], v[1], &gpu_work, &mut power);
        self.prev = current;
        (
            [
                Some(cpu),
                (!gpu.is_empty()).then_some(gpu),
                Some(mem),
                Some(disk),
                network,
                (!power.is_empty()).then_some(power),
                vram,
            ],
            ticks.max(1.) / 100. / self.hz,
        )
    }
}
// A block stores exact intervals and compressed records indexed by process.
// Only a partially visible block needs decoding during zoom or hover.
// Independently limit compressed payload and the uncompressed indices.
// A PID churn workload can defeat compression even with few live tasks.
const MAX_OPEN_ROWS: usize = 8192;
const MAX_PAYLOAD: usize = 12 * 1024 * 1024;
const MAX_INDEX: usize = 131_072;
struct Block {
    start: f64,
    end: f64,
    keys: Vec<Key>,
    data: [Vec<u8>; METRIC_COUNT],
    sums: Metrics,
}
struct Interval {
    start: f64,
    end: f64,
    metrics: Metrics,
}
#[derive(Default)]
pub struct Rankings {
    blocks: VecDeque<Block>,
    last_gap: [Option<f64>; METRIC_COUNT],
    open: Vec<Interval>,
    open_rows: usize,
    pub live: Metrics,
}
fn add(out: &mut Option<Ranking>, src: &Option<Ranking>, factor: f64) {
    if let Some(m) = src {
        let dst = out.get_or_insert_with(Ranking::new);
        for (k, v) in m {
            *dst.entry(k.clone()).or_default() += v * factor;
        }
    }
}
impl Rankings {
    pub fn push(&mut self, start: f64, end: f64, mut m: Metrics, cpu_factor: f64) {
        if m.iter().all(Option::is_none) {
            self.last_gap.fill(Some(end));
        } else if m[4].is_none() {
            self.last_gap[4] = Some(end);
        }
        self.live = m.clone();
        for (i, values) in m.iter_mut().enumerate() {
            if let Some(r) = values {
                for v in r.values_mut() {
                    *v *= if i == 0 { cpu_factor } else { end - start };
                }
            }
        }
        self.open_rows += m.iter().flatten().map(Ranking::len).sum::<usize>();
        self.open.push(Interval {
            start,
            end,
            metrics: m,
        });
        if self.open.len() == 30 || self.open_rows >= MAX_OPEN_ROWS {
            let mut keys = vec![];
            let mut index = HashMap::new();
            let mut sums = Metrics::default();
            let data = std::array::from_fn(|i| {
                let mut bytes = Vec::new();
                for s in &self.open {
                    add(&mut sums[i], &s.metrics[i], 1.);
                    if let Some(r) = &s.metrics[i] {
                        bytes.extend_from_slice(&s.start.to_le_bytes());
                        bytes.extend_from_slice(&s.end.to_le_bytes());
                        bytes.extend_from_slice(&(r.len() as u32).to_le_bytes());
                        // HashMap iteration order changes on each sample. A stable
                        // order lets DEFLATE reuse identical runs of RSS readings.
                        let mut ordered: Vec<_> = r.iter().collect();
                        ordered.sort_unstable_by_key(|(k, _)| k.pid);
                        for (k, v) in ordered {
                            let id = index.entry(k).or_insert_with(|| {
                                keys.push(k.clone());
                                (keys.len() - 1) as u32
                            });
                            bytes.extend_from_slice(&id.to_le_bytes());
                            bytes.extend_from_slice(&v.to_le_bytes());
                        }
                    }
                }
                let mut enc =
                    flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
                enc.write_all(&bytes).unwrap();
                enc.finish().unwrap()
            });
            self.blocks.push_back(Block {
                start: self.open[0].start,
                end,
                keys,
                data,
                sums,
            });
            self.open.clear();
            self.open_rows = 0;
            let (mut bytes, mut entries) = (0, 0);
            let mut keep = 0;
            for b in self.blocks.iter().rev() {
                bytes += b.data.iter().map(Vec::capacity).sum::<usize>();
                entries += b.keys.capacity()
                    + b.sums
                        .iter()
                        .flatten()
                        .map(Ranking::capacity)
                        .sum::<usize>();
                if bytes > MAX_PAYLOAD || entries > MAX_INDEX {
                    break;
                }
                keep += 1;
            }
            self.blocks.drain(..self.blocks.len() - keep);
        }
        while self.blocks.front().is_some_and(|b| b.end <= end - 3600.) {
            self.blocks.pop_front();
        }
    }
    pub fn partial(&self, metric: usize, since: f64) -> bool {
        self.last_gap[metric].is_some_and(|t| t > since)
            || self
                .blocks
                .front()
                .map(|b| b.start)
                .or_else(|| self.open.first().map(|s| s.start))
                .is_some_and(|t| t > since)
    }
    pub fn totals(&self, i: usize, since: f64) -> Option<Ranking> {
        let mut out = None;
        for s in self.open.iter().filter(|s| s.end > since) {
            add(
                &mut out,
                &s.metrics[i],
                (s.end - since.max(s.start)) / (s.end - s.start),
            )
        }
        for b in self.blocks.iter().rev() {
            if b.end <= since {
                break;
            }
            if since <= b.start {
                add(&mut out, &b.sums[i], 1.);
                continue;
            }
            let mut bytes = Vec::new();
            flate2::read::DeflateDecoder::new(&b.data[i][..])
                .read_to_end(&mut bytes)
                .ok()?;
            let mut data = &bytes[..];
            while !data.is_empty() {
                let a = f64::from_le_bytes(*take::<8>(&mut data)?);
                let z = f64::from_le_bytes(*take::<8>(&mut data)?);
                let n = u32::from_le_bytes(*take::<4>(&mut data)?) as usize;
                let rows = data.split_off(..12 * n)?;
                if z <= since {
                    continue;
                }
                let r = out.get_or_insert_with(Ranking::new);
                for row in rows.as_chunks::<12>().0 {
                    let id = u32::from_le_bytes(row[..4].try_into().ok()?) as usize;
                    let v = f64::from_le_bytes(row[4..].try_into().ok()?);
                    *r.entry(b.keys.get(id)?.clone()).or_default() +=
                        v * (z - a.max(since)) / (z - a);
                }
            }
        }
        out
    }
}
fn take<'a, const N: usize>(s: &mut &'a [u8]) -> Option<&'a [u8; N]> {
    s.split_off(..N)?.try_into().ok()
}
#[cfg(test)]
mod tests {
    use super::*;
    fn key(id: u32, start: u64) -> Key {
        Key {
            pid: id,
            start,
            name: "example".into(),
        }
    }
    #[test]
    fn power_excludes_idle_and_unseen_work() {
        let mut floor = PowerFloor::default();
        let mut out = Ranking::new();
        let a = key(1, 1);
        let b = key(2, 1);
        let loads = Ranking::from([(a.clone(), 5.)]);
        floor.allocate(0., Some(10.), Some(5.), &loads, &mut out);
        assert_eq!(out[&a], 0.5);
        out.clear();
        floor.allocate(1., Some(20.), Some(50.), &loads, &mut out);
        assert_eq!(out[&a], 1.5);
        out.clear();
        floor.allocate(
            2.,
            Some(30.),
            Some(100.),
            &Ranking::from([(a.clone(), 80.), (b.clone(), 80.)]),
            &mut out,
        );
        assert_eq!(out[&a] + out[&b], 30.);
        out.clear();
        floor.allocate(3., Some(30.), Some(5.), &loads, &mut out);
        assert!(out[&a] <= 1.5);
        out.clear();
        floor.allocate(121., Some(20.), None, &loads, &mut out);
        assert_eq!(out[&a], 1.);
        floor.allocate(122., None, Some(10.), &loads, &mut out);
        assert_eq!(out[&a], 1.);
    }
    #[test]
    fn gpu_exit_and_pid_reuse() {
        let snapshot = |start| {
            Snapshot::from([(
                1,
                Counter {
                    key: key(1, start),
                    ticks: 1,
                    rss: 1,
                    disk: None,
                },
            )])
        };
        let prev = snapshot(1);
        assert_eq!(gpu_owner(1, &prev, &Snapshot::new()), Some(&key(1, 1)));
        assert_eq!(gpu_owner(1, &prev, &snapshot(2)), None);
    }
    #[test]
    fn chrome_helpers() {
        assert_eq!(
            browser_helper(Path::new("/opt/google/chrome/chrome_crashpad_handler")),
            Some("chrome")
        );
        assert_eq!(
            browser_helper(Path::new("/opt/other/chrome_crashpad_handler")),
            None
        );
    }
    #[test]
    fn grouped_dashboard_rankings() {
        use crate::{dashboard::View, history::History};
        let chrome = |id| Key {
            pid: id,
            start: 1,
            name: "chrome".into(),
        };
        let mut r = Rankings::default();
        let mut h = History::default();
        for t in 0..=300 {
            h.append(t as f64, [Some(1.); VALUE_COUNT]);
            if t == 0 {
                continue;
            }
            let values = if t <= 180 {
                Ranking::from([(key(4, 1), 20.)])
            } else {
                Ranking::from([(chrome(1), 5.), (chrome(2), 4.), (key(3, 1), 8.)])
            };
            r.push(
                t as f64 - 1.,
                t as f64,
                std::array::from_fn(|_| Some(values.clone())),
                1.,
            );
        }
        let mut view = View::new(
            Config::parse("codex_weekly=true").unwrap(),
            "",
            &json!({}),
            16e9,
        );
        view.frame(&h, 170, 41, 120, [Some(30.), None, None, None]);
        let idle = view.with_hover(None, &r, "12:00:00", 300.);
        assert!(idle[39].contains("Codex weekly"));
        assert!(idle[40].contains("Top energy 2m  1. chrome ~0.3000 Wh  2. example"));
        for i in 0..METRIC_COUNT {
            let hover = view.with_hover(Some(i), &r, "12:00:00", 300.);
            for line in &hover[39..] {
                assert!(line.contains("1. chrome") && line.contains("2. example"));
                assert_eq!(line.matches("chrome").count(), 1);
            }
        }
        view.frame(&h, 170, 41, 300, [Some(30.), None, None, None]);
        let longer = view.with_hover(None, &r, "12:00:00", 300.);
        assert!(longer[40].contains("Top energy 5m  1. example ~1.2667 Wh  2. chrome"));
    }
    #[test]
    fn memory_hover_switches_live_and_total() {
        let mut h = crate::history::History::default();
        let mut r = Rankings::default();
        let mut values = Metrics::default();
        let mut gpu = key(2, 1);
        gpu.name = "blender".into();
        values[2] = Some(Ranking::from([(key(1, 1), 1048576.)]));
        values[VRAM] = Some(Ranking::from([(gpu, 2097152.)]));
        for t in 0..=60 {
            h.append(t as f64, [Some(1.); VALUE_COUNT]);
            if t > 0 {
                r.push(t as f64 - 1., t as f64, values.clone(), 1.);
            }
        }
        let mut view =
            crate::dashboard::View::new(Config::parse("").unwrap(), "", &json!({}), 16e9);
        view.frame(&h, 170, 41, 120, [None; 4]);
        let y = (0..41).find(|&y| view.panel_at((0, y)) == Some(2)).unwrap();
        for (x, app, size) in [(84, "example", 1), (85, "blender", 2), (84, "example", 1)] {
            let lines = view.with_hover(view.panel_at((x, y)), &r, "12:00:00", 60.);
            assert!(lines[39].contains(&format!("{app} {size}.0 MiB")));
            assert!(lines[40].contains(&format!("{app} {size}.00 MiB·min")));
        }
    }
    #[test]
    fn stat_and_io() {
        let fields = (0..30).map(|k| k.to_string()).collect::<Vec<_>>().join(" ");
        let c = parse(
            8,
            format!("8 (test)\nname) {fields}").as_bytes(),
            &Snapshot::new(),
        )
        .unwrap();
        assert_eq!(&*c.key.name, "test)?name");
        assert_eq!((c.key.start, c.ticks, c.rss), (19, 23, 21));
        assert_eq!(
            disk(b"rchar: 55\nread_bytes: 4096\nwrite_bytes: 64\ncancelled_write_bytes: 32\n"),
            Some((4096, 64))
        );
        assert_eq!(disk(b"rchar: 1"), None)
    }
    #[test]
    fn interval_rankings() {
        let mut r = Rankings::default();
        let mut raw = vec![];
        for i in 0..94 {
            let m = std::array::from_fn(|j| {
                if (i + j) % 4 == 0 {
                    None
                } else {
                    Some(Ranking::from([(
                        key(12, (i / 23) as u64),
                        i as f64 + j as f64 / 3.,
                    )]))
                }
            });
            raw.push(m.clone());
            r.push(i as f64, i as f64 + 1., m, 0.5)
        }
        for since in [0., 0.25, 30., 55.75, 89.5, 93., 94.] {
            for metric in 0..METRIC_COUNT {
                let mut expected = None;
                for (i, m) in raw.iter().enumerate() {
                    let time = i as f64;
                    let dt = time + 1. - time.max(since);
                    if dt > 0. {
                        add(
                            &mut expected,
                            &m[metric],
                            if metric == 0 { dt / 2. } else { dt },
                        )
                    }
                }
                let actual = r.totals(metric, since);
                assert_eq!(actual.is_none(), expected.is_none());
                if let Some(expected) = expected {
                    let a = actual.unwrap();
                    assert_eq!(a.len(), expected.len());
                    for (k, v) in expected {
                        assert!((a[&k] - v).abs() < 1e-8)
                    }
                }
            }
        }
    }
    #[test]
    fn oversized_process_table_backs_off_and_recovers() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut sampler = Sampler::start(Some(2));
        sampler.prev.insert(2, test_counter(2));
        fs::create_dir(root.join("1")).unwrap();
        let fields = (0..30).map(|k| k.to_string()).collect::<Vec<_>>().join(" ");
        fs::write(root.join("1/stat"), format!("1 (example) {fields}")).unwrap();
        assert!(scan(root, &Snapshot::new(), Some(2), Instant::now()).is_none());
        for i in 2..=4096 {
            fs::write(root.join(i.to_string()), "").unwrap();
        }
        let now = Instant::now();
        assert!(sampler.scan_at(root, now).is_none());
        assert!(sampler.prev.is_empty());
        for i in 2..=4096 {
            fs::remove_file(root.join(i.to_string())).unwrap();
        }
        assert!(
            sampler
                .scan_at(root, now + Duration::from_secs(9))
                .is_none()
        );
        let next = sampler.scan_at(root, now + RETRY_DELAY).unwrap();
        assert_eq!(next.len(), 1);
        assert!(next.contains_key(&1));
    }

    #[test]
    fn history_limits_pid_churn_and_marks_truncated_totals() {
        let mut r = Rankings::default();
        for t in 0..180 {
            let mut m = Metrics::default();
            m[2] = Some(
                (0..MAX_PIDS as u32)
                    .map(|i| (key(i, t), i as f64))
                    .collect(),
            );
            r.push(t as f64, t as f64 + 1., m, 1.);
            assert!(r.open_rows < MAX_OPEN_ROWS);
        }
        let start = r.blocks.front().unwrap().start;
        assert!(start > 0. && r.partial(2, 0.) && !r.partial(2, start));
        assert!(r.totals(2, 0.).unwrap().len() < MAX_INDEX);
        assert_eq!(r.totals(2, 179.).unwrap().len(), MAX_PIDS);
        r.push(180., 181., Metrics::default(), 0.);
        assert!(r.partial(2, 179.));
        assert!(!r.partial(2, 181.));
        assert!(r.live.iter().all(Option::is_none));
    }
    #[test]
    fn hour_of_history() {
        let mut r = Rankings::default();
        let keys: Vec<_> = (0..160).map(|i| key(i, i as u64)).collect();
        for t in 0..3700 {
            let m = std::array::from_fn(|i| {
                Some(
                    keys.iter()
                        .take([30, 2, 160, 4, 4, 30, 8][i])
                        .enumerate()
                        .map(|(j, k)| {
                            (
                                k.clone(),
                                (j + 1) as f64 * [0.01, 1., 4194304., 0.1, 0.2, 0.5, 8388608.][i],
                            )
                        })
                        .collect(),
                )
            });
            r.push(t as f64, t as f64 + 1., m, 1.);
        }
        assert!(r.blocks.len() <= 120);
        for since in [100., 102.5, 3500., 3699., 100.] {
            assert_eq!(
                r.totals(VRAM, since).unwrap()[&keys[0]],
                (3700. - since) * 8388608.
            );
            assert_eq!(
                r.totals(2, since).unwrap()[&keys[0]],
                (3700. - since) * 4194304.
            )
        }
    }
}
