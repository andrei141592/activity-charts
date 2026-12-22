//! Standalone RAPL reader. No network, configuration or user input.
use std::{fs, io, path::Path, time::Duration};
fn monotonic() -> f64 {
    unsafe {
        let mut t = std::mem::zeroed();
        libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t);
        t.tv_sec as f64 + t.tv_nsec as f64 * 1e-9
    }
}
fn watts(before: Option<u64>, after: Option<u64>, limit: Option<u64>, seconds: f64) -> Option<f64> {
    let (a, b) = (before?, after?);
    if seconds <= 0. {
        return None;
    }
    let diff = if b >= a {
        b - a
    } else {
        limit?.checked_sub(a)?.checked_add(b)?
    };
    let value = diff as f64 / 1e6 / seconds;
    (value < 5000.).then_some(value)
}
fn energy(p: &Path, k: &str) -> Option<u64> {
    fs::read_to_string(p.join(k)).ok()?.trim().parse().ok()
}
fn main() -> io::Result<()> {
    let mut domains = vec![];
    for e in fs::read_dir("/sys/class/powercap")?.flatten() {
        let path = e.path();
        let name = e.file_name();
        if let Some(("intel-rapl" | "amd-rapl", id)) = name.to_string_lossy().split_once(':')
            && id.parse::<u32>().is_ok()
            && fs::read_to_string(path.join("name")).is_ok_and(|s| s.starts_with("package"))
        {
            domains.push((
                path.clone(),
                energy(&path, "max_energy_range_uj"),
                energy(&path, "energy_uj"),
            ));
        }
    }
    if domains.is_empty() {
        return Err(io::Error::other("No supported package energy counters"));
    }
    let mut start = monotonic();
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let now = monotonic();
        let mut sum = Some(0.);
        for (p, limit, old) in &mut domains {
            let new = energy(p, "energy_uj");
            sum = sum
                .zip(watts(*old, new, *limit, now - start))
                .map(|(x, y)| x + y);
            *old = new;
        }
        let text = sum.map_or("-".into(), |x| format!("{x:.3}"));
        let tmp = "/run/activity-power/sample.tmp";
        fs::write(tmp, format!("{now} {text} -\n"))?;
        fs::rename(tmp, "/run/activity-power/sample")?;
        start = now;
    }
}
#[test]
fn wrap() {
    assert_eq!(
        watts(Some(99000000), Some(1000000), Some(100000000), 1.),
        Some(2.)
    );
    assert_eq!(watts(None, Some(3), None, 1.), None);
    assert_eq!(watts(Some(5), Some(1), None, 1.), None)
}
