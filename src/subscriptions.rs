use super::*;
use chrono::{DateTime, Local};
use std::io::{Read, Seek, SeekFrom, Write};
fn cache() -> PathBuf {
    config::base("XDG_CACHE_HOME", ".cache").join("activity-charts/claude.json")
}
fn percent(v: &Value) -> Num {
    v.as_f64().filter(|x| (0.0..=100.).contains(x))
}
pub fn claude() -> Result<(), Box<dyn std::error::Error>> {
    let payload: Value =
        serde_json::from_reader(io::stdin()).map_err(|_| "invalid Claude status or cache")?;
    if !payload.is_object() {
        return Err("invalid Claude status".into());
    }
    let v = &payload["rate_limits"]["seven_day"];
    let path = cache();
    if v.is_null() || v == &json!({}) {
        if path.exists() {
            fs::remove_file(path)?
        }
        return Ok(());
    }
    let used = percent(&v["used_percentage"]).ok_or("invalid Claude status")?;
    let reset = v["resets_at"].as_i64().ok_or("invalid Claude status")?;
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    write!(tmp, "{}", json!({"used":used,"reset":reset}))?;
    tmp.persist(path)?;
    println!("Claude weekly {used}% used");
    Ok(())
}
fn claude_value(now: i64) -> Num {
    let v: Value = serde_json::from_slice(&fs::read(cache()).ok()?).ok()?;
    percent(&v["used"]).filter(|_| v["reset"].as_i64().unwrap_or(0) > now)
}
type Weekly = (String, i64, f64);
fn snapshot(path: &Path) -> Option<Weekly> {
    let mut f = fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(262144))).ok()?;
    let mut tail = Vec::with_capacity(262144);
    f.take(262144).read_to_end(&mut tail).ok()?;
    tail.rsplit(|&c| c == 10).find_map(|line| {
        if !line.windows(13).any(|s| s == b"\"token_count\"") {
            return None;
        }
        let e: Value = serde_json::from_slice(line).ok()?;
        let p = &e["payload"];
        let r = &p["rate_limits"];
        if e["type"] != "event_msg" || p["type"] != "token_count" || r["limit_id"] != "codex" {
            return None;
        }
        for k in ["primary", "secondary"] {
            let w = &r[k];
            if w["window_minutes"] == 10080 {
                return Some((
                    e["timestamp"].as_str()?.into(),
                    w["resets_at"].as_i64()?,
                    percent(&w["used_percent"])?,
                ));
            }
        }
        None
    })
}
fn codex() -> Num {
    let root = config::base("CODEX_HOME", ".codex").join("sessions");
    let now = Local::now();
    let mut files = vec![];
    for d in 0..8 {
        let date = (now - chrono::Duration::days(d))
            .format("%Y/%m/%d")
            .to_string();
        for p in hardware::files(root.join(date)) {
            if p.file_name()
                .unwrap_or_default()
                .as_encoded_bytes()
                .starts_with(b"rollout-")
                && p.extension().is_some_and(|x| x == "jsonl")
                && let Ok(t) = p.metadata().and_then(|m| m.modified())
            {
                files.push((t, p))
            }
        }
    }
    files.sort_unstable_by(|a, b| b.cmp(a));
    let (_, reset, used) = files
        .iter()
        .take(8)
        .filter_map(|(_, p)| snapshot(p))
        .max_by(|a, b| a.0.cmp(&b.0))?;
    (reset > now.timestamp()).then_some(used)
}
fn ag(group: &str) -> Num {
    let raw = hardware::command("10", &["agy", "usage", "--json"])?;
    let payload: Value = serde_json::from_str(&raw).ok()?;
    weekly_group(&payload, group)
}
fn weekly_group(payload: &Value, group: &str) -> Num {
    for entry in payload["command"]["data"]["groups"].as_array()? {
        if entry["name"] != group {
            continue;
        }
        for b in entry["buckets"].as_array()? {
            if b["window"] != "weekly" {
                continue;
            }
            if let Some(t) = b["reset_time"].as_str()
                && DateTime::parse_from_rfc3339(t).ok()?.timestamp() <= Local::now().timestamp()
            {
                continue;
            }
            return b["remaining_fraction"]
                .as_f64()
                .filter(|x| (0.0..=1.).contains(x))
                .map(|x| 100. * (1. - x));
        }
    }
    None
}
#[derive(Default)]
pub struct Monitor {
    pub values: [Num; 3],
    next: f64,
    next_ag: f64,
    job: Option<std::thread::JoinHandle<Num>>,
}
impl Monitor {
    pub fn update(&mut self, cfg: &Config, time: f64) {
        let options = &cfg.data["subscriptions"];
        if self.job.as_ref().is_some_and(|j| j.is_finished()) {
            self.values[2] = self.job.take().unwrap().join().ok().flatten()
        }
        for s in &cfg.subs {
            match s.as_str() {
                "codex" if time >= self.next => self.values[0] = codex(),
                "claude" if time >= self.next => {
                    self.values[1] = claude_value(Local::now().timestamp())
                }
                "antigravity" if time >= self.next_ag && self.job.is_none() => {
                    let group = options["antigravity"]["group"].as_str().unwrap().to_owned();
                    self.job = Some(std::thread::spawn(move || ag(&group)));
                    self.next_ag =
                        time + options["antigravity"]["refresh_seconds"].as_f64().unwrap();
                }
                _ => (),
            }
        }
        if time >= self.next {
            self.next = time + options["refresh_seconds"].as_f64().unwrap()
        }
    }
}
#[test]
fn weekly_token() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("log");
    let event = json!({"timestamp":"test","type":"event_msg","payload":{"type":"token_count","rate_limits":{"limit_id":"codex","secondary":{"window_minutes":10080,"used_percent":55.5,"resets_at":1000}}}});
    fs::write(&p, format!("{event}\ninvalid\n")).unwrap();
    assert_eq!(snapshot(&p), Some(("test".into(), 1000, 55.5)));
}
#[test]
fn antigravity_group() {
    let payload = json!({"command":{"data":{"groups":[{
    "name":"GPU", "buckets":[{"window":"daily","remaining_fraction":0.2},
    {"window":"weekly","reset_time":"2000-01-01T00:00:00Z","remaining_fraction":0.57},
    {"window":"weekly","remaining_fraction":0.87}]
    }]}}});
    assert_eq!(weekly_group(&payload, "GPU"), Some(13.));
    assert_eq!(weekly_group(&payload, "Other"), None)
}
