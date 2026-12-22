//! Receipt-compatible user installer. All targets come from the current environment.
use clap::Parser;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const ID: &str = "activity-charts-v1";
#[derive(Parser)]
struct Args {
    #[arg(long,conflicts_with_all=["omarchy","skill"])]
    remove: bool,
    #[arg(long)]
    omarchy: bool,
    #[arg(long)]
    skill: bool,
}
fn parents(p: &Path) -> Result<()> {
    for d in p.ancestors().skip(1) {
        match d.symlink_metadata() {
            Ok(m) if !m.is_dir() => {
                return Err(format!("Unsafe directory {} for {}", d.display(), p.display()).into());
            }
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => (),
        }
    }
    Ok(())
}
fn fingerprint(p: &Path) -> Result<Option<Value>> {
    parents(p)?;
    let m = match p.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if !m.is_file() || m.nlink() != 1 || m.uid() != unsafe { libc::getuid() } {
        return Err(format!("Unsafe file {}", p.display()).into());
    }
    let mut f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(p)?;
    let m2 = f.metadata()?;
    if m.dev() != m2.dev() || m.ino() != m2.ino() {
        return Err(format!("Changed {}", p.display()).into());
    }
    let mut digest = Sha256::new();
    io::copy(&mut f, &mut digest)?;
    Ok(Some(json!([
        m.dev(),
        m.ino(),
        m.ctime() * 1_000_000_000 + m.ctime_nsec(),
        format!("{:x}", digest.finalize())
    ])))
}
fn key(p: &Path) -> Result<&str> {
    p.to_str().ok_or_else(|| "invalid installation path".into())
}
fn check(p: &Path, records: &Value) -> Result<Option<Value>> {
    let current = fingerprint(p)?;
    if let Some(ref f) = current
        && records.get(key(p)?) != Some(f)
    {
        return Err(format!("Unmanaged or changed file: {}", p.display()).into());
    }
    Ok(current)
}
fn publish(p: &Path, content: &[u8], mode: u32, previous: Option<&Value>) -> Result<Value> {
    parents(p)?;
    let d = p.parent().unwrap();
    fs::create_dir_all(d)?;
    let mut tmp = tempfile::NamedTempFile::new_in(d)?;
    tmp.write_all(content)?;
    tmp.as_file()
        .set_permissions(fs::Permissions::from_mode(mode))?;
    if let Some(expected) = previous {
        if fingerprint(p)?.as_ref() != Some(expected) {
            return Err(format!("Changed during install: {}", p.display()).into());
        }
        tmp.persist(p)?;
    } else {
        tmp.persist_noclobber(p)?;
    }
    fingerprint(p)?.ok_or_else(|| "Missing published file".into())
}
fn save(receipt: &Path, records: &Value, prev: &mut Option<Value>) -> Result<()> {
    let bytes = serde_json::to_vec(&json!({(ID):records}))?;
    *prev = Some(publish(receipt, &bytes, 0o600, prev.as_ref())?);
    Ok(())
}
fn run(a: Args) -> Result<()> {
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("missing HOME")?);
    let base = |k: &str, d: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(d))
    };
    let config = base("XDG_CONFIG_HOME", ".config").join("activity-charts");
    let data = base("XDG_DATA_HOME", ".local/share");
    let receipt = config.join(".install-v1.json");
    let skill = home.join(".agents/skills/activity-charts");
    let targets = [
        (
            home.join(".local/bin/activity-charts"),
            "dist/activity-charts",
        ),
        (
            data.join("applications/activity-charts.desktop"),
            "integrations/omarchy/activity-charts.desktop",
        ),
        (
            data.join("icons/hicolor/scalable/apps/activity-charts.svg"),
            "integrations/omarchy/activity-charts.svg",
        ),
        (skill.join("SKILL.md"), "skills/activity-charts/SKILL.md"),
        (
            skill.join("agents/openai.yaml"),
            "skills/activity-charts/agents/openai.yaml",
        ),
    ];
    if !config.is_absolute() || targets.iter().any(|(p, _)| !p.is_absolute()) {
        return Err("Use absolute HOME and XDG paths".into());
    }
    parents(&receipt)?;
    if a.remove && !receipt.exists() && !receipt.is_symlink() {
        println!("No installation receipt. Preserving all files.");
        return Ok(());
    }
    fs::create_dir_all(&config)?;
    let lock = File::open(&config)?;
    lock.lock()?;
    let mut prev = fingerprint(&receipt)?;
    let mut records = if prev.is_some() {
        let mut value: Value = serde_json::from_slice(&fs::read(&receipt)?)?;
        if !value[ID].is_object() {
            return Err("Invalid installation receipt".into());
        }
        value[ID].take()
    } else {
        json!({})
    };
    if a.remove {
        for (p, _) in targets.iter().rev() {
            if records.get(key(p)?).is_none() {
                continue;
            }
            match check(p, &records) {
                Ok(Some(_)) => {
                    fs::remove_file(p)?;
                    if p.starts_with(&skill) {
                        let _ = fs::remove_dir(p.parent().unwrap());
                    }
                }
                Ok(None) => (),
                Err(e) => eprintln!("Preserving {e}"),
            }
            records.as_object_mut().unwrap().remove(key(p)?);
        }
        if records.as_object().unwrap().is_empty() {
            if prev.is_some() && fingerprint(&receipt)? == prev {
                fs::remove_file(receipt)?;
            }
        } else {
            save(&receipt, &records, &mut prev)?
        }
        println!("Removed verified Activity Charts files. Your settings are preserved.");
        return Ok(());
    }
    let add_skill = a.skill
        && !skill.is_symlink()
        && (!skill.exists()
            || targets[3..]
                .iter()
                .any(|(p, _)| records.get(p.to_string_lossy().as_ref()).is_some()));
    if a.skill && !add_skill {
        eprintln!("Preserving existing skill {}", skill.display())
    }
    let mut plan = vec![];
    for (i, (p, src)) in targets.iter().enumerate() {
        if i == 0 || (i <= 2 && a.omarchy) || (i >= 3 && add_skill) {
            plan.push((
                p,
                fs::read(src)?,
                if i == 0 { 0o755 } else { 0o644 },
                check(p, &records)?,
            ));
        }
    }
    let settings = config.join("activity.toml");
    let default = if settings.exists() || settings.is_symlink() {
        None
    } else {
        Some(fs::read("activity.example.toml")?)
    };
    for (p, content, mode, old) in plan {
        records[key(p)?] = publish(p, &content, mode, old.as_ref())?;
        save(&receipt, &records, &mut prev)?;
    }
    if let Some(bytes) = default {
        publish(&settings, &bytes, 0o644, None)?;
    }
    println!(
        "Installed Activity Charts {} in {}",
        env!("CARGO_PKG_VERSION"),
        targets[0].0.display()
    );
    Ok(())
}
fn main() {
    if let Err(e) = run(Args::parse()) {
        eprintln!("install: {e}");
        std::process::exit(1)
    }
}
