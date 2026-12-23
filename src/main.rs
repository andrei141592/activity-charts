use clap::{Parser, Subcommand};
use config::{Config, NAMES};
use hardware::Hardware;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, IsTerminal},
    path::{Path, PathBuf},
    time::Duration,
};
mod config;
mod dashboard;
mod hardware;
mod history;
mod nvidia;
mod process;
mod runtime;
mod sixel;
mod subscriptions;
mod tcp;
type Num = Option<f64>;
// Usage, temperatures, outgoing rates, disk busy, total/CPU/GPU/other/battery watts, RAM temperature, VRAM used/total bytes.
const VALUE_COUNT: usize = 20;
type Values = [Num; VALUE_COUNT];
#[derive(Parser)]
#[command(
    args_conflicts_with_subcommands = true,
    version,
    about = "Linux resource monitor. Run without arguments for the dashboard."
)]
struct Args {
    #[arg(long)]
    claude_status: bool,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}
#[derive(Subcommand)]
enum Cmd {
    Status {
        #[arg(long)]
        json: bool,
        #[arg(long, default_value_t = 1.)]
        interval: f64,
    },
    Top {
        metric: String,
        #[arg(long)]
        json: bool,
        #[arg(long, default_value_t = 1.)]
        interval: f64,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    Sensors {
        #[arg(long)]
        json: bool,
    },
    Doctor {
        #[arg(long)]
        json: bool,
    },
    Config {
        #[arg(value_parser=["show","validate"])]
        action: String,
        #[arg(long)]
        json: bool,
    },
}
fn status(v: Values) -> Value {
    let source = if v[16].is_some() {
        "battery"
    } else if v[13].is_some() && v[14].is_some() {
        "cpu_gpu_sum"
    } else if v[12].is_some() {
        "partial"
    } else {
        "unavailable"
    };
    json!({
        "cpu": {"usage_percent": v[0], "temperature_c": v[5], "power_watts": v[13]},
        "gpu": {"usage_percent": v[1], "temperature_c": v[6], "power_watts": v[14]},
        "memory": {"usage_percent": v[2]},
        "disk": {"read_mb_s": v[3], "write_mb_s": v[9], "busy_percent": v[11], "temperature_c": v[7]},
        "network": {"download_mb_s": v[4], "upload_mb_s": v[10], "wifi_temperature_c": v[8]},
        "power": {"total_watts": v[12], "source": source, "other_watts": v[15]}
    })
}
fn run(a: Args) -> Result<Option<(&'static str, Value)>, Box<dyn std::error::Error>> {
    let cfg = Config::load()?;
    if a.claude_status {
        subscriptions::claude()?;
        return Ok(None);
    }
    if let Some(Cmd::Config { action, .. }) = &a.cmd {
        let path = config::path();
        return Ok(Some((
            "config",
            if action == "show" {
                cfg.data
            } else {
                json!({"valid":true,"path":path,"defaults":!path.exists()})
            },
        )));
    }
    if a.cmd.is_none() && !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        return Err("Interactive terminal required. Try activity-charts status --json.".into());
    }
    let mut choices = cfg.data["hardware"].clone();
    let mut top = None;
    let mut max = 10;
    if let Some(Cmd::Top { metric, limit, .. }) = &a.cmd {
        if *limit == 0 {
            return Err("limit must be positive".into());
        }
        max = *limit;
        let i = NAMES
            .iter()
            .position(|k| k == metric)
            .ok_or("invalid metric")?;
        if !matches!(i, 1 | 5) {
            choices["gpu"] = json!("off")
        }
        top = Some(i);
    }
    if a.cmd.is_none() {
        runtime::run(cfg)?;
        return Ok(None);
    }
    let mut hw = Hardware::discover(&choices, Path::new("/sys"));
    let interval = match a.cmd {
        Some(Cmd::Sensors { .. }) => return Ok(Some(("sensors", hw.info))),
        Some(Cmd::Doctor { .. }) => {
            let mut warnings = Vec::new();
            for k in ["gpu", "disk", "network", "battery"] {
                let s = &hw.info["selected"][k];
                if (s.is_null() || s == &json!([]))
                    && choices[k] != "off"
                    && !(k == "battery" && choices[k] == "auto")
                {
                    warnings.push(format!(
                        "{k} unavailable. Check [hardware] and activity-charts sensors."
                    ))
                }
            }
            if hw.info["package_reader"] != true {
                warnings.push(
                    "CPU watts unavailable. Check the optional activity-power service.".into(),
                )
            }
            if !hw.vendor.is_empty() && hw.gpu()[0].is_none() {
                warnings.push("Driver does not report GPU utilization.".into())
            }
            if tcp::snapshot().is_err() {
                warnings.push(
                    "TCP rankings unavailable: SOCK_DIAG failed or exceeded its sampling budget."
                        .into(),
                )
            }
            return Ok(Some((
                "doctor",
                json!({"warnings":warnings,"config":config::path(),"devices":hw.info,"version":env!("CARGO_PKG_VERSION")}),
            )));
        }
        Some(Cmd::Top { interval, .. } | Cmd::Status { interval, .. }) => interval,
        _ => unreachable!(),
    };
    if !(0.1..=60.).contains(&interval) {
        return Err("interval must be 0.1 to 60".into());
    }
    let mut sampler = top.map(|_| process::Sampler::start(top));
    if hw.vendor == "Intel" {
        hw.gpu();
    }
    let a = hw.counters();
    std::thread::sleep(Duration::from_secs_f64(interval));
    let b = hw.counters();
    let v = if top.is_none() || top == Some(5) {
        hw.sample(&a, &b)
    } else {
        [None; VALUE_COUNT]
    };
    if let Some(i) = top {
        let (m, _) =
            sampler
                .as_mut()
                .unwrap()
                .sample(&mut hw, b.ticks - a.ticks, b.time - a.time, &v);
        let processes: Vec<_> = m[i]
            .as_ref()
            .map(process::sorted)
            .unwrap_or_default()
            .into_iter()
            .take(max)
            .map(|(k, x)| json!({"pid":k.pid,"name":*k.name,"value":x}))
            .collect();
        let unit = ["percent", "percent", "bytes", "MB/s", "MB/s", "W"][i];
        Ok(Some((
            "top",
            json!({"metric":NAMES[i],"unit":unit,"available":m[i].is_some(),"estimated":i==5,"processes":processes}),
        )))
    } else {
        Ok(Some(("status", status(v))))
    }
}
fn fail(code: i32, msg: &str, structured: bool) -> ! {
    if structured {
        eprintln!("{}", json!({"schema_version":1,"code":code,"error":msg}))
    } else {
        eprintln!("{msg}")
    }
    std::process::exit(code)
}
fn main() {
    let structured = std::env::args_os().any(|a| a == "--json");
    let args = Args::try_parse().unwrap_or_else(|e| {
        if e.exit_code() == 0 {
            e.exit()
        } else {
            fail(2, &e.to_string(), structured)
        }
    });
    match run(args) {
        Ok(Some((cmd, data))) => {
            if structured {
                println!("{}", json!({"schema_version":1,"command":cmd,"data":data}))
            } else {
                println!("{}", serde_json::to_string_pretty(&data).unwrap())
            }
        }
        Ok(None) => (),
        Err(e) => fail(
            if e.is::<io::Error>() { 1 } else { 2 },
            &e.to_string(),
            structured,
        ),
    }
}
