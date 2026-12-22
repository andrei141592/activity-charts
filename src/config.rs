use crate::*;
use std::collections::HashSet;
pub const NAMES: [&str; 6] = ["cpu", "gpu", "memory", "disk", "network", "power"];
pub const WINDOWS: [usize; 5] = [2, 5, 15, 30, 60];
pub fn base(var: &str, default: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(default)
    })
}
pub fn path() -> PathBuf {
    let p = std::env::var_os("ACTIVITY_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            base("XDG_CONFIG_HOME", ".config").join("activity-charts/activity.toml")
        });
    if let Ok(t) = p.strip_prefix("~") {
        base("HOME", "").join(t)
    } else {
        p
    }
}
#[derive(Clone)]
pub struct Config {
    pub data: Value,
    pub order: Vec<usize>,
    pub extra: Vec<usize>,
    pub temps: Vec<usize>,
    pub zoom: usize,
    pub gib: bool,
    pub scales: [f64; 3],
    pub subs: Vec<String>,
}
fn merge(dst: &mut Value, src: Value) -> Result<(), String> {
    for (k, v) in src.as_object().ok_or("expected a TOML table")? {
        let d = dst
            .get_mut(k)
            .ok_or_else(|| format!("unknown options: {k}"))?;
        if d.is_object() {
            merge(d, v.clone())?
        } else {
            *d = v.clone()
        }
    }
    Ok(())
}
fn integer(v: &Value, key: &str, min: u64, max: u64) -> Result<u64, String> {
    v[key]
        .as_u64()
        .filter(|x| (min..=max).contains(x))
        .ok_or_else(|| format!("{key} must be an integer between {min} and {max}"))
}
impl Config {
    pub fn load() -> Result<Self, Box<dyn std::error::Error>> {
        let p = path();
        let raw = match fs::read_to_string(&p) {
            Ok(s) => s,
            Err(e)
                if e.kind() == io::ErrorKind::NotFound
                    && !p.is_symlink()
                    && std::env::var_os("ACTIVITY_CONFIG").is_none() =>
            {
                String::new()
            }
            Err(e) => return Err(io::Error::new(e.kind(), format!("{}: {e}", p.display())).into()),
        };
        Ok(Self::parse(&raw)?)
    }
    pub fn parse(raw: &str) -> Result<Self, String> {
        let mut data: Value = toml::from_str(include_str!("../activity.example.toml")).unwrap();
        let mut input: Value = toml::from_str(raw).map_err(|e| e.message().to_string())?;
        if let Some(old) = input.as_object_mut().unwrap().remove("codex_weekly")
            && old.as_bool().ok_or("expected a codex_weekly boolean")?
        {
            data["subscriptions"]["enabled"] = json!(["codex"])
        }
        merge(&mut data, input)?;
        let list = |k: &str| -> Result<Vec<usize>, String> {
            data[k]
                .as_array()
                .ok_or_else(|| format!("expected list for {k}"))?
                .iter()
                .map(|n| {
                    NAMES
                        .iter()
                        .position(|v| n == v)
                        .ok_or_else(|| format!("invalid panel in {k}"))
                })
                .collect()
        };
        let mut order = list("order")?;
        let extra = list("extra_rows")?;
        let mut temps = list("temperatures")?;
        if !order.contains(&5) {
            order.push(5)
        }
        if order.len() != 6 || order.iter().collect::<HashSet<_>>().len() != 6 {
            return Err("order must include each panel exactly once".into());
        }
        if extra.is_empty() || temps.iter().any(|i| matches!(i, 2 | 5)) {
            return Err("invalid extra_rows or temperatures".into());
        }
        temps.sort();
        temps.dedup();
        for (k, v) in data["hardware"].as_object().unwrap() {
            let s = v.as_str().unwrap_or("");
            if !s.starts_with(|c: char| c.is_ascii_alphanumeric())
                || !s
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
            {
                return Err(format!("invalid device name for {k}"));
            }
        }
        let gib = match data["memory_unit"].as_str() {
            Some("GB") => false,
            Some("GiB") => true,
            _ => return Err("memory_unit must be GB or GiB".into()),
        };
        // Older settings used "live" or 0 for a width-dependent window.
        let zoom = if data["default_minutes"] == "live" || data["default_minutes"] == 0 {
            0
        } else {
            WINDOWS
                .iter()
                .position(|m| data["default_minutes"] == *m)
                .ok_or("invalid default_minutes")?
        };
        let mut scales = [0.; 3];
        for (i, k) in ["power_watts", "disk_mb_s", "network_mb_s"]
            .iter()
            .enumerate()
        {
            scales[i] = integer(&data["scales"], k, 0, 99999)? as f64
        }
        let s = &data["subscriptions"];
        integer(s, "bar_width", 4, 40)?;
        integer(s, "refresh_seconds", 5, 3600)?;
        integer(&s["antigravity"], "refresh_seconds", 60, 86400)?;
        if !s["antigravity"]["group"].is_string() {
            return Err("invalid antigravity group".into());
        }
        let subs: Vec<String> = serde_json::from_value(s["enabled"].clone())
            .map_err(|_| "invalid subscriptions.enabled")?;
        if subs.iter().enumerate().any(|(i, k)| {
            !matches!(k.as_str(), "claude" | "codex" | "antigravity") || subs[..i].contains(k)
        }) {
            return Err("invalid or duplicate subscription".into());
        }
        for (k, a) in [("order", &order), ("temperatures", &temps)] {
            data[k] = json!(a.iter().map(|&i| NAMES[i]).collect::<Vec<_>>())
        }
        data["default_minutes"] = json!(WINDOWS[zoom]);
        Ok(Self {
            data,
            order,
            extra,
            temps,
            zoom,
            gib,
            scales,
            subs,
        })
    }
}
#[test]
fn validate() {
    for s in ["", "default_minutes='live'", "default_minutes=0"] {
        let cfg = Config::parse(s).unwrap();
        assert_eq!(cfg.zoom, 0);
        assert_eq!(cfg.data["default_minutes"], 2);
    }
    assert_eq!(Config::parse("codex_weekly=true").unwrap().subs, ["codex"]);
    for s in [
        "order=[]",
        "temperatures=['memory']",
        "[hardware]\ngpu='../x'",
        "[scales]\nnetwork_mb_s=-1",
        "[subscriptions]\nenabled=['codex','codex']",
        "default_minutes=1",
        "memory_unit='foo'",
        "bad=true",
    ] {
        assert!(Config::parse(s).is_err(), "{s}")
    }
}
