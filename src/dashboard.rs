use super::*;
use crate::{
    history::{History, Plot, Range},
    process::{Ranking, Rankings, VRAM},
    sixel::Tiles,
};
use std::fmt::Write;
use std::os::unix::fs::MetadataExt;
type Color = u32;
const BARS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
pub fn len(s: &str) -> usize {
    s.chars().count()
}
fn short(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
fn style(s: &mut String, f: Color, b: Color, bold: bool) {
    write!(
        s,
        "\x1b[0;{};38;2;{};{};{};48;2;{};{};{}m",
        if bold { 1 } else { 22 },
        f >> 16,
        f >> 8 & 255,
        f & 255,
        b >> 16,
        b >> 8 & 255,
        b & 255
    )
    .unwrap()
}
fn paint(text: &str, f: Color, b: Color, bold: bool) -> String {
    let mut s = String::with_capacity(text.len() + 48);
    style(&mut s, f, b, bold);
    s.push_str(text);
    s
}
fn speed(rate: Num) -> String {
    let Some(x) = rate else { return "—".into() };
    for (k, u) in [
        (1000., "GB/s"),
        (1., "MB/s"),
        (0.001, "kB/s"),
        (1e-6, "B/s"),
    ] {
        if x >= k || k == 1e-6 {
            return format!("{:.1} {u}", x / k);
        }
    }
    unreachable!()
}
fn scale(i: usize, cfg: &Config, p: &Plot) -> Option<Range> {
    if i < 3 {
        return Some(Range(0., 100.));
    }
    let ceiling = cfg.scales[[1, 2, 0][i - 3]];
    if ceiling > 0. {
        return Some(Range(0., ceiling));
    }
    if i == 5 {
        return p.ranges[12];
    }
    let peak = p
        .cols
        .iter()
        .map(|v| v[i].unwrap_or_default().max(v[i + 6].unwrap_or_default()))
        .fold(0., f64::max);
    if peak <= 0. {
        return Some(Range(0., 0.001));
    }
    let step = 10f64.powf(peak.log10().floor() - 1.);
    Some(Range(0., (peak / step).ceil() * step))
}

fn bar_height(range: Option<Range>, x: Num, rows: usize) -> usize {
    let (Some(range), Some(x)) = (range, x) else {
        return 0;
    };
    if x == 0. {
        return 0;
    }
    ((range.fraction(x) * (rows * 8) as f64).ceil() as usize).max(1)
}

fn overlay(values: &[Num], rows: usize, range: Option<Range>) -> (Vec<Vec<u8>>, Vec<Num>) {
    let mut dots = vec![vec![0; values.len()]; rows];
    let mut ticks = vec![None; rows];
    let Some(range @ Range(low, high)) = range else {
        return (dots, ticks);
    };
    if high == low {
        ticks[if low == 0. { 0 } else { rows / 2 }] = Some(low)
    } else {
        ticks[0] = Some(low);
        ticks[rows - 1] = Some(high);
        if rows >= 5 && rows % 2 == 1 {
            ticks[rows / 2] = Some((high + low) / 2.)
        }
    }
    let bits = [[64, 4, 2, 1], [128, 32, 16, 8]];
    let mut prev: Option<usize> = None;
    for (x, v) in values.iter().enumerate() {
        let Some(v) = v else {
            prev = None;
            continue;
        };
        let frac = range.fraction(*v);
        let y = (frac * (rows * 4 - 1) as f64).round_ties_even() as usize;
        dots[y / 4][x] |= bits[0][y % 4] | bits[1][y % 4];
        if let Some(a) = prev {
            for z in a.min(y) + 1..a.max(y) {
                let side = usize::from(z.abs_diff(a) <= z.abs_diff(y));
                dots[z / 4][x - side] |= bits[side][z % 4]
            }
        }
        prev = Some(y);
    }
    (dots, ticks)
}
#[derive(Default)]
struct Theme {
    stamp: Option<(u64, i64, i64)>,
    colors: Value,
}
impl Theme {
    fn refresh(&mut self) {
        let path = config::base("XDG_STATE_HOME", ".local/state")
            .join("omarchy/current/theme/colors.toml");
        let stamp = path
            .metadata()
            .ok()
            .map(|m| (m.ino(), m.mtime(), m.mtime_nsec()));
        if stamp != self.stamp {
            self.stamp = stamp;
            self.colors = toml::from_str(&hardware::read(path)).unwrap_or_default()
        }
    }
    fn get(&self, key: &str, default: u32) -> Color {
        self.colors[key]
            .as_str()
            .and_then(|s| s.strip_prefix('#'))
            .filter(|s| s.len() == 6)
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .unwrap_or(default)
    }
}
pub struct View {
    pub cfg: Config,
    theme: Theme,
    tiles: Tiles,
    mem: f64,
    titles: [String; 6],
    pub lines: Vec<String>,
    targets: Vec<Option<usize>>,
    has_vram: bool,
    pub start: f64,
    pub width: usize,
    pub seconds: usize,
    pub cell: Option<(usize, usize)>,
}
fn gpu_title(model: &str) -> String {
    if model.is_empty() {
        "GPU".into()
    } else {
        format!("GPU · {}", short(model, 25))
    }
}
impl View {
    pub fn set_gpu_model(&mut self, model: &str) {
        self.titles[1] = gpu_title(model);
    }
    pub fn new(cfg: Config, model: &str, info: &Value, total: f64) -> Self {
        let mut titles = ["CPU", "GPU", "Memory", "Disk", "Network", "Power"].map(String::from);
        titles[1] = gpu_title(model);
        if let Some(d) = info["selected"]["disk"].as_str() {
            titles[3] += &format!(
                " · {}",
                if d.starts_with("nvme") {
                    "NVMe".to_owned()
                } else {
                    short(d, 16)
                }
            )
        }
        let mem = total / if cfg.gib { 1073741824. } else { 1e9 };
        Self {
            cfg,
            theme: Theme::default(),
            tiles: Tiles::default(),
            mem,
            titles,
            lines: vec![],
            targets: vec![],
            has_vram: false,
            start: 0.,
            width: 0,
            seconds: 0,
            cell: None,
        }
    }
    fn bg(&self) -> Color {
        self.theme.get("background", 0x1a1b26)
    }
    fn fg(&self) -> Color {
        self.theme.get("foreground", 0xa9b1d6)
    }
    fn dim(&self) -> Color {
        self.theme.get("muted", 0x414868)
    }
    fn trace(&self) -> Color {
        self.theme.get("yellow", 0xe0af68)
    }
    fn blue(&self) -> Color {
        self.theme.get("blue", 0x7aa2f7)
    }
    fn ink(&self, s: &str, f: Color, bold: bool) -> String {
        paint(s, f, self.bg(), bold)
    }
    pub fn frame(&mut self, h: &History, w: usize, height: usize, seconds: usize, usage: [Num; 4]) {
        self.lines.clear();
        self.targets.clear();
        if w < 44 || height < 16 {
            self.lines.push(short("Resize to 44 × 16 or larger", w));
            return;
        }
        self.width = w.min(620);
        self.seconds = seconds;
        self.theme.refresh();
        let plot = h.plot(self.width - 20, seconds);
        self.start = plot.start;
        let live = &h.samples.back().unwrap().1;
        // A header and a bottom border belong to each chart. At the minimum
        // height the bottom corners sit on the plot row itself.
        let available = height - 2;
        let count = self.cfg.order.len();
        let panel_height = available / count;
        let footer = panel_height >= 3;
        let rows = panel_height - 1 - usize::from(footer);
        // Keep the footer flush against the last chart and distribute any
        // leftover lines between charts, never inside their plotting areas.
        let gaps = available % count;
        let mut spaces = [false; 6];
        for gap in 1..=gaps {
            let ideal = gap * count;
            let divisor = gaps + 1;
            let mut end = (ideal + divisor / 2) / divisor;
            if (ideal % divisor) * 2 == divisor {
                let left = self.cfg.order[end - 2];
                let right = self.cfg.order[end - 1];
                if self.cfg.extra.iter().find(|&&i| i == left || i == right) == Some(&left) {
                    end -= 1;
                }
            }
            spaces[end - 1] = true;
        }
        for (pos, space) in spaces.into_iter().enumerate() {
            let i = self.cfg.order[pos];
            self.panel(&plot, live, i, rows, footer);
            self.targets.resize(self.lines.len(), Some(i));
            if space {
                self.lines
                    .push(self.ink(&" ".repeat(self.width), self.fg(), false));
                self.targets.push(None);
            }
        }
        let width = self.footer_width();
        let meter = self.meters(width, usage);
        let blank = self.ink(&" ".repeat(width), self.fg(), false);
        self.lines.extend(self.footer([meter, blank]));
    }

    pub fn panel_at(&self, (x, y): (usize, usize)) -> Option<usize> {
        if x >= self.width {
            return None;
        }
        let panel = self.targets.get(y).copied().flatten()?;
        if panel == 2 && self.has_vram && x >= self.width.div_ceil(2) {
            Some(VRAM)
        } else {
            Some(panel)
        }
    }

    fn footer_width(&self) -> usize {
        self.width - if self.width >= 72 { 29 } else { 16 }
    }

    fn keys(&self) -> [String; 2] {
        let mode = interval_label(self.seconds);
        let keys = if self.width >= 72 {
            [
                format!("{mode:>4}   − longer   + shorter"),
                "r reset    q quit   ".to_owned(),
            ]
        } else {
            [format!("−/+  {mode}"), "r reset q quit".to_owned()]
        };
        let cols = self.width - self.footer_width();
        keys.map(|key| self.ink(&format!("{key:>cols$}"), self.fg(), false))
    }
    fn footer(&self, mut left: [String; 2]) -> [String; 2] {
        for (line, key) in left.iter_mut().zip(self.keys()) {
            *line += &key;
        }
        left
    }

    fn panel(&mut self, p: &Plot, v: &Values, i: usize, rows: usize, footer: bool) {
        let w = self.width;
        let width = w - 20;
        let bg = self.bg();
        let fg = self.fg();
        let dim = self.dim();
        let trace = self.trace();
        let dual = matches!(i, 3 | 4);
        let power = i == 5;
        let memory = i == 2;
        let accent = self.theme.get(
            ["magenta", "blue", "green", "magenta", "red", "magenta"][i],
            if power { 0xad8ee6 } else { 0x7aa2f7 },
        );
        let mut load = self.theme.get(
            ["blue", "cyan", "green", "magenta", "red", "blue"][i],
            0x7aa2f7,
        );
        if load == trace {
            load = self.theme.get("accent", 0x7aa2f7)
        }
        let other = self.theme.get("green", 0x9ece6a);
        let colors = [
            self.blue(),
            self.theme.get("cyan", 0x449dab),
            self.theme.get("green", 0x9ece6a),
        ];
        let divisor = if self.cfg.gib { 1073741824. } else { 1e9 };
        let unit = if self.cfg.gib { "GiB" } else { "GB" };
        let sensor = self
            .cfg
            .temps
            .contains(&i)
            .then_some([5, 6, 17, 7, 8, 17][i]);
        let ink = |s: &str, col| paint(s, col, bg, false);
        let bold = |s: &str, col| paint(s, col, bg, true);
        let mut header = ink("╭─┤", accent);
        let mut details = vec![(String::new(), dim); rows];
        if power {
            let bat = v[16].is_some();
            let both = v[13].is_some() && v[14].is_some();
            let source = if bat {
                "Battery total"
            } else if both {
                "CPU+GPU total"
            } else {
                "Partial"
            };
            let watts = |x: Num| x.map_or("—".into(), |x| format!("{x:.1}W"));
            let mut labels = vec![(format!(" Power · {source} {} ", watts(v[12])), accent)];
            for (j, key) in ["CPU", "GPU", "~Other"].iter().enumerate() {
                if j != 2 || v[15].is_some() {
                    labels.push((format!(" {key} {} ", watts(v[13 + j])), colors[j]))
                }
            }
            let size = |a: &[(String, Color)]| a.iter().map(|(s, _)| len(s)).sum::<usize>();
            if size(&labels) > w - 6 {
                labels.truncate(3)
            }
            if size(&labels) > w - 6 {
                let source = if bat {
                    "BAT"
                } else if both {
                    "Sum"
                } else {
                    "Part"
                };
                labels = vec![
                    (format!(" Power {source} {}", watts(v[12])), accent),
                    (format!(" CPU {}", watts(v[13])), colors[0]),
                    (format!(" GPU {}", watts(v[14])), colors[1]),
                ];
                if size(&labels) > w - 6 {
                    labels[0].0 = labels[0].0.replace(" Power", "")
                }
            }
            let mut space = w - 5;
            for (s, col) in labels {
                let s = short(&s, space);
                space -= len(&s);
                header += &bold(&s, col)
            }
            header += &ink(&format!("├{}╮", "─".repeat(space)), accent);
            let entries: Vec<_> = (0..3).filter(|&j| p.energy[j].is_some()).collect();
            if entries.len() == 3 && (4..=5).contains(&rows) {
                details[0] = ("Total Wh".into(), accent);
                for (j, label) in ["", "CPU", "GPU"].into_iter().enumerate() {
                    let value = p.energy[j].unwrap();
                    let amount = (0..=3)
                        .rev()
                        .map(|n| format!("{value:.n$}"))
                        .map(|v| {
                            if j > 0 && v.starts_with("0.") {
                                v[1..].to_string()
                            } else {
                                v
                            }
                        })
                        .find(|v| v.len() <= if j == 0 { 8 } else { 4 })
                        .unwrap_or_else(|| "999+".into());
                    let row = if j == 0 { 1 } else { rows - 3 + j };
                    let text = if j == 0 {
                        amount
                    } else {
                        format!("{label} {amount:>4}")
                    };
                    details[row] = (text, [accent, colors[0], colors[1]][j]);
                }
            } else {
                let paired = rows >= 2 * entries.len();
                for (k, &j) in entries.iter().take(rows).enumerate() {
                    let pos = (k as f64 * (rows - 1 - paired as usize) as f64
                        / (entries.len() - 1).max(1) as f64)
                        .round_ties_even() as usize;
                    let value = p.energy[j].unwrap();
                    let key = ["Total", "CPU", "GPU"][j];
                    let col = [accent, colors[0], colors[1]][j];
                    let amount = (0..=3)
                        .rev()
                        .map(|n| format!("{value:.n$}"))
                        .find(|s| s.len() <= 5)
                        .unwrap_or("9999+".into());
                    if paired {
                        details[pos] = (key.into(), col);
                        details[pos + 1] = (format!("{amount} Wh"), col)
                    } else {
                        details[pos] = (format!("{}{amount}Wh", &key[..1]), col)
                    }
                }
            }
        } else if memory {
            let ram = v[2].map_or("—".into(), |x| format!("{x:.1}%"));
            let vram = v[18].zip(v[19]);
            let has_vram = vram.is_some() || p.cols.iter().any(|c| c[18].is_some());
            self.has_vram = has_vram;
            let mut left = if has_vram {
                format!(" RAM bars {ram} ")
            } else {
                format!(" RAM {ram} ")
            };
            let mut right = if has_vram {
                let pct = vram.map_or("—".into(), |(u, t)| format!("{:.1}%", 100. * u / t));
                format!(" VRAM dots {pct} ")
            } else {
                String::new()
            };
            let room = w - 8 - len(&left) - len(&right);
            let amounts = |u: f64, t: f64| format!("{u:.2} / {t:.2} {unit} ");
            let a = v[2]
                .map(|x| amounts(self.mem * x / 100., self.mem))
                .unwrap_or_default();
            let b = vram
                .map(|(u, t)| amounts(u / divisor, t / divisor))
                .unwrap_or_default();
            if len(&a) + len(&b) <= room {
                left += &a;
                right += &b;
            }
            if let Some(t) = v[17] {
                let temp = format!("· {t:.1}°C ");
                if len(&left) + len(&right) + len(&temp) + 8 <= w {
                    left += &temp;
                }
            }
            header += &bold(&left, load);
            header += &ink("├", accent);
            if !right.is_empty() {
                header += &ink(&"─".repeat(w - 7 - len(&left) - len(&right)), accent);
                header += &ink("┤", accent);
                header += &bold(&right, trace);
            } else {
                header += &ink(&"─".repeat(w - 6 - len(&left)), accent);
            }
            header += &ink("─╮", accent);
        } else {
            let mut name = self.titles[i].clone();
            if w < 82 {
                name = name.split(" ·").next().unwrap().into()
            }
            let percent = |x: f64| format!("{x:.1}%");
            let mut left = format!(" {} ", v[i].map_or("—".into(), percent));
            let mut second = String::new();
            let temp = sensor.map(|k| v[k].map_or("—".into(), |x| format!("{x:.1}°C")));
            let mut right = temp
                .as_ref()
                .map(|t| format!(" ⠶ {}{t} ", if i == 4 { "Wi-Fi " } else { "" }))
                .unwrap_or_default();
            if dual {
                let (a, b) = if i == 3 {
                    ("Read", "Write")
                } else {
                    ("Down", "Up")
                };
                if i == 3 && !footer && w >= 82 {
                    left = format!(" Read ↑ {} ", speed(v[i]));
                    second = format!(" Write ↓ {} · log ", speed(v[i + 6]));
                } else {
                    left = format!(" {a} {} ", speed(v[i]));
                    second = format!(" {b} {} ", speed(v[i + 6]));
                }
                if w < 68 {
                    name = if i == 3 { "SSD".into() } else { "Net".into() };
                    let small = |x| {
                        speed(x)
                            .replace(' ', "")
                            .replace("/s", "")
                            .replace(".0B", "B")
                    };
                    left = format!(" {} {} ", &a[..1], small(v[i]));
                    second = format!("{} {} ", &b[..1], small(v[i + 6]));
                    right = temp.map(|t| format!(" {t} ")).unwrap_or_default()
                }
            }
            if i == 3
                && w >= 82
                && let Some(busy) = v[11]
            {
                left = format!(" {} busy {left}", percent(busy));
            }
            let available = w - 9 - len(&name) - len(&left) - len(&right);
            second = short(&second, available.saturating_sub(1));
            let gap = available - len(&second);
            header += &bold(&format!(" {name} "), fg);
            header += &bold(&left, load);
            header += &bold(&second, other);
            header += &ink(
                &format!(
                    "├{}{}",
                    "─".repeat(gap),
                    if right.is_empty() { "─" } else { "┤" }
                ),
                accent,
            );
            header += &bold(&right, trace);
            header += &ink("─╮", accent);
        }
        self.lines.push(header);
        let range = scale(i, &self.cfg, p);
        let Range(low, scale) = range.unwrap_or(Range(0., 0.));
        let values: Vec<_> = p
            .cols
            .iter()
            .map(|c| {
                if memory {
                    c[18].map(|x| x / divisor)
                } else {
                    sensor.and_then(|k| c[k])
                }
            })
            .collect();
        let trace_range = if memory {
            p.ranges[18].map(|Range(a, b)| Range(a / divisor, b / divisor))
        } else if dual {
            values
                .iter()
                .flatten()
                .map(|&x| Range(x, x))
                .reduce(|mut r, x| {
                    r.include(x.0);
                    r
                })
        } else {
            sensor.and_then(|k| p.ranges[k])
        };
        let (dots, ticks) = overlay(&values, rows, trace_range);
        let traced = ticks.iter().any(Option::is_some);
        let split = if dual { rows / 2 } else { 0 };
        let denominator = (scale * 1000.).ln_1p();
        let heights: Vec<[usize; 3]> = p
            .cols
            .iter()
            .map(|c| {
                if power {
                    let x = c[12].unwrap_or_default();
                    let size = bar_height(range, c[12], rows) as f64;
                    let a = c[13].unwrap_or_default();
                    let b = c[14].unwrap_or_default();
                    let divisor = x.max(a + b).max(f64::MIN_POSITIVE);
                    [
                        (size * a / divisor).round_ties_even() as usize,
                        (size * (a + b) / divisor).round_ties_even() as usize,
                        size as usize,
                    ]
                } else if dual {
                    let height = |x: Num, r: usize| {
                        (((x.unwrap_or_default() * 1000.).ln_1p() * (r * 8) as f64 / denominator)
                            .ceil() as usize)
                            .max(c[0].is_some() as usize)
                    };
                    [
                        height(c[i], rows - split),
                        height(c[i + 6], split.max(1)),
                        0,
                    ]
                } else {
                    [bar_height(range, c[i], rows), 0, 0]
                }
            })
            .collect();
        for level in (0..rows).rev() {
            let lower = level < split;
            let tick =
                level == 0 || level == rows - 1 || (!power && rows >= 5 && 2 * level == rows - 1);
            let fill = if power {
                accent
            } else if lower {
                other
            } else {
                load
            };
            let mut axis = if dual {
                if level == 0 || level == rows - 1 {
                    speed(Some(scale)).replace(".0 ", " ")
                } else {
                    String::new()
                }
            } else if tick && range.is_some() {
                let value = if rows == 1 || level == rows - 1 {
                    scale
                } else if level == 0 {
                    low
                } else {
                    (low + scale) / 2.
                };
                let unit = if power { " W" } else { "%" };
                let label = format!("{value:.2}");
                format!(
                    "{}{unit}",
                    label.trim_end_matches('0').trim_end_matches('.')
                )
            } else {
                String::new()
            };
            if len(&axis) > 8 {
                axis = short(&axis.replace(' ', ""), 8)
            }
            let mut row = ink(if footer { "│" } else { "╰" }, accent)
                + &ink(&format!("{axis:>8}"), fill)
                + &ink(if tick { "┤" } else { "│" }, dim);
            let depth = 8 * if lower {
                split - 1 - level
            } else {
                level - split
            };
            let mut prev = None;
            for (j, h) in heights.iter().enumerate() {
                let n = h[if power { 2 } else { lower as usize }]
                    .saturating_sub(depth)
                    .min(8);
                let mask = dots[level][j];
                let (ch, f, b) = if dual && rows == 1 && (n > 0 || h[1] > 0) {
                    // In a one-row chart use the upper and lower Braille halves
                    // for the two directions so uploads remain visible.
                    let up = [0, 0x12, 0x1b][n.div_ceil(4)];
                    let down = [0, 0x24, 0xe4][h[1].min(8).div_ceil(4)];
                    (char::from_u32(0x2800 + up + down).unwrap(), fill, bg)
                } else if self.cell.is_none() && mask != 0 && (n == 0 || n == 8) {
                    (
                        char::from_u32(0x2800 + mask as u32).unwrap(),
                        trace,
                        if n == 0 { bg } else { fill },
                    )
                } else if n == 0 {
                    (
                        if (width - j).is_multiple_of(10) || (tick && j % 2 == 0) {
                            '·'
                        } else {
                            ' '
                        },
                        dim,
                        bg,
                    )
                } else if power {
                    let tail = if p.cols[j][15].is_some() {
                        colors[2]
                    } else {
                        accent
                    };
                    let part = |y| {
                        if y < h[0] {
                            colors[0]
                        } else if y < h[1] {
                            colors[1]
                        } else {
                            tail
                        }
                    };
                    let a = part(depth);
                    let z = part(depth + n - 1);
                    if n == 8 && a != z {
                        (
                            BARS[(depth..depth + 8).filter(|&k| part(k) == a).count()],
                            a,
                            z,
                        )
                    } else {
                        (BARS[n], z, bg)
                    }
                } else if lower {
                    (BARS[8 - n], bg, fill)
                } else {
                    (BARS[n], fill, bg)
                };
                if prev != Some((f, b)) {
                    style(&mut row, f, b, false);
                    prev = Some((f, b))
                }
                row.push(ch);
            }
            if power {
                let (text, c) = &details[rows - 1 - level];
                row += &ink("│", dim);
                row += &bold(&format!("{text:^8}"), *c)
            } else {
                let label = match ticks[level] {
                    Some(x) if memory && x == 0. => format!("0 {unit}"),
                    Some(x) if memory => (0..=3)
                        .rev()
                        .map(|n| format!("{x:.n$} {unit}"))
                        .find(|s| len(s) <= 8)
                        .unwrap_or_else(|| format!("{x:.1e}")),
                    Some(x) => format!("{x:.1}°C"),
                    None if dual && !traced && level == rows - 1 => "  log".into(),
                    _ => String::new(),
                };
                row += &ink(if ticks[level].is_some() { "├" } else { "│" }, dim);
                row += &ink(&format!("{label:<8}"), trace);
            }
            row += &ink(if footer { "│" } else { "╯" }, accent);
            if let Some(cell) = self.cell {
                self.tiles
                    .trace(&mut row, &dots[level], cell, trace, self.lines.len() + 1)
            }
            self.lines.push(row)
        }
        if footer {
            let text = if i == 3 {
                let note = if traced {
                    " Read ↑   Write ↓ · log "
                } else {
                    " Read ↑   Write ↓ "
                };
                format!("╰──┤{note}├{}╯", "─".repeat(w - 6 - len(note)))
            } else {
                format!("╰{}╯", "─".repeat(w - 2))
            };
            self.lines.push(ink(&text, accent))
        }
    }
    fn meters(&self, space: usize, usage: [Num; 4]) -> String {
        let blank = |n| self.ink(&" ".repeat(n), self.fg(), false);
        let keys: Vec<_> = self
            .cfg
            .subs
            .iter()
            .flat_map(|key| {
                std::iter::once(key.as_str()).chain((key == "claude").then_some("session"))
            })
            .collect();
        let count = keys.len();
        if count == 0 {
            return blank(space);
        }
        let max = self.cfg.data["subscriptions"]["bar_width"]
            .as_u64()
            .unwrap() as usize;
        for mode in 0..4 {
            let mut parts = vec![];
            let gap = if mode < 2 { 3 } else { 1 };
            let mut base = gap * (count - 1);
            for &key in &keys {
                let (name, x, col) = match key {
                    "codex" => ("Codex", usage[0], self.blue()),
                    "claude" => ("Claude", usage[1], self.trace()),
                    "session" => ("Claude", usage[3], self.trace()),
                    _ => ("Antigravity", usage[2], self.theme.get("green", 0x9ece6a)),
                };
                let label = match mode {
                    0 if key == "session" => "Claude 5h ".into(),
                    _ if key == "session" => "5h ".into(),
                    2 if key == "claude" => "Claude 7d ".into(),
                    3 if key == "claude" => "CL7d ".into(),
                    0 => format!("{name} weekly "),
                    1 => format!("{name} 7d "),
                    2 => format!("{name} "),
                    _ => format!("{} ", &name[..1]),
                };
                let pct = x
                    .map(|v| {
                        format!(
                            "{}%{}",
                            format!("{v:.1}").trim_end_matches(".0"),
                            if mode == 0 { " used" } else { "" }
                        )
                    })
                    .unwrap_or("—".into());
                base += len(&label) + len(&pct);
                parts.push((label, pct, x, col))
            }
            if base + 2 > space {
                continue;
            }
            let mut size = ((space - base - 2) / count).saturating_sub(1).min(max);
            if size < 4 {
                if mode < 2 {
                    continue;
                }
                size = 0
            }
            let mut items = vec![];
            for (label, pct, x, col) in parts {
                let mut item = self.ink(&label, self.fg(), false);
                if size > 0 {
                    let n = (size as f64 * 8. * x.unwrap_or_default() / 100.).round_ties_even()
                        as usize;
                    let mut fill = "█".repeat(n / 8);
                    if !n.is_multiple_of(8) {
                        fill.push(" ▏▎▍▌▋▊▉".chars().nth(n % 8).unwrap())
                    }
                    item += &self.ink(&fill, col, false);
                    item += &self.ink(
                        &(if x.is_some() { "░" } else { "·" }.repeat(size - len(&fill)) + " "),
                        self.dim(),
                        false,
                    );
                }
                item += &self.ink(&pct, col, true);
                items.push(item)
            }
            return items.join(&blank(gap))
                + &blank(space - base - if size > 0 { count * (size + 1) } else { 0 });
        }
        blank(space)
    }
    pub fn with_hover(
        &self,
        hover: Option<usize>,
        r: &Rankings,
        time: &str,
        end: f64,
    ) -> Vec<String> {
        let mut lines = self.lines.clone();
        if self.targets.is_empty() {
            return lines;
        }
        let first = self.targets.len();
        let width = self.footer_width();
        let duration = end - self.start;
        let window = interval_label(self.seconds);
        let partial = r.partial(hover.unwrap_or(5), self.start);
        let recorded = if partial {
            "  (partial)".into()
        } else if duration < self.seconds as f64 - 1. {
            format!("  ({duration:.0}s recorded)")
        } else {
            String::new()
        };
        let Some(i) = hover else {
            let energy = ranking(
                r.totals(5, self.start).as_ref(),
                5,
                width,
                format!("Top energy {window}{recorded}"),
                if partial {
                    "Energy (partial)"
                } else {
                    "Energy"
                }
                .into(),
                true,
            );
            let [_, keys] = self.keys();
            lines[first + 1] = self.ink(&energy, self.blue(), false) + &keys;
            return lines;
        };
        let name = [
            "CPU",
            "GPU SM",
            "RAM RSS",
            "Disk I/O",
            "TCP traffic",
            "Power est.",
            "VRAM",
        ][i];
        let memory = match i {
            2 => " RAM",
            VRAM => " VRAM",
            _ => "",
        };
        let live = ranking(
            r.live[i].as_ref(),
            i,
            width,
            format!("LIVE  {name}  {time}"),
            if width < 40 {
                format!("LIVE{memory}")
            } else {
                format!("LIVE {name}")
            },
            false,
        );
        let title = format!("TOTAL {window}{memory}{recorded}");
        let total = ranking(
            r.totals(i, self.start).as_ref(),
            i,
            width,
            title,
            if partial {
                "TOTAL (partial)".into()
            } else if width < 40 {
                format!("TOTAL{memory}")
            } else {
                format!("TOTAL {window}{memory}")
            },
            true,
        );
        let footer = self.footer([
            self.ink(&live, self.fg(), false),
            self.ink(&total, self.blue(), false),
        ]);
        lines[first..].clone_from_slice(&footer);
        lines
    }
}
fn interval_label(seconds: usize) -> String {
    if seconds == 3600 {
        "1h".into()
    } else {
        format!("{}m", seconds / 60)
    }
}

// Aggregate before ranking so multiple small workers can outrank one large process.
// Keep the original PID and start time for sampling, historical clipping and the CLI.
fn grouped(data: &Ranking) -> Vec<(&str, f64)> {
    let mut groups = std::collections::HashMap::<&str, f64>::new();
    for (key, value) in data {
        *groups.entry(&key.name).or_default() += value;
    }
    let mut ranked: Vec<_> = groups.into_iter().collect();
    ranked.sort_unstable_by(|(a, x), (b, y)| y.total_cmp(x).then(a.cmp(b)));
    ranked
}
fn ranking(
    data: Option<&Ranking>,
    i: usize,
    w: usize,
    mut s: String,
    brief: String,
    total: bool,
) -> String {
    if data.is_none_or(|m| m.is_empty()) {
        let status = if data.is_none() {
            "Unavailable"
        } else if total {
            "No activity"
        } else {
            "No current activity"
        };
        if len(&s) + 3 + len(status) > w {
            s = brief.clone()
        }
        s += &format!("   {status}");
    }
    for (j, (name, v)) in data
        .map(grouped)
        .unwrap_or_default()
        .into_iter()
        .enumerate()
    {
        let amount = match (i, total) {
            (0, true) => format!("{v:.2} CPU-s"),
            (1, true) => format!("{:.2} SM-s", v / 100.),
            (2 | VRAM, true) => format!("{:.2} MiB·min", v / 1048576. / 60.),
            (5, true) => format!("~{:.4} Wh", v / 3600.),
            (_, true) => speed(Some(v)).trim_end_matches("/s").into(),
            (0 | 1, false) => format!("{v:.2}%"),
            (2 | VRAM, false) => format!("{:.1} MiB", v / 1048576.),
            (5, false) => format!("~{v:.2} W"),
            _ => speed(Some(v)),
        };
        let suffix = format!(" {amount}");
        let entry = format!("  {}. {name}{suffix}", j + 1);
        if len(&s) + len(&entry) > w {
            if j == 0 {
                s = format!(
                    "{brief}  {}{suffix}",
                    short(name, w.saturating_sub(len(&brief) + len(&suffix) + 2))
                )
            }
            break;
        }
        s += &entry
    }
    format!("{:<w$}", short(&s, w))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn plain(line: &str) -> String {
        let mut chars = line.split("\x1bP").next().unwrap().chars();
        let mut out = String::new();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                chars.next();
                chars.by_ref().find(|c| c.is_ascii_alphabetic());
            } else {
                out.push(c)
            }
        }
        out
    }
    #[test]
    fn session_axes_use_raw_bounds_and_respect_fixed_power() {
        let cfg = Config::parse("").unwrap();
        let mut h = History::default();
        for (t, x) in [(0., 20.), (1., 80.), (500., 50.)] {
            h.append(t, [Some(x); VALUE_COUNT]);
        }
        let p = h.plot(44, 120);
        let axis = scale(5, &cfg, &p);
        assert_eq!(axis, Some(Range(20., 80.)));
        assert_eq!(bar_height(axis, Some(20.), 4), 1);
        assert_eq!(bar_height(axis, Some(50.), 4), 16);
        assert_eq!(bar_height(axis, Some(80.), 4), 32);
        assert_eq!(bar_height(Some(Range(50., 50.)), Some(50.), 4), 16);
        assert_eq!(bar_height(Some(Range(0., 0.)), Some(0.), 4), 0);
        for i in [3, 4] {
            assert_eq!(scale(i, &cfg, &p), Some(Range(0., 50.)));
        }
        let fixed = Config::parse("[scales]\npower_watts=100").unwrap();
        assert_eq!(scale(5, &fixed, &p), Some(Range(0., 100.)));
    }
    #[test]
    fn percentage_axes_stay_fixed_at_every_zoom() {
        let cfg = Config::parse("").unwrap();
        let mut h = History::default();
        for (t, x) in [(0., None), (1., Some(25.)), (500., Some(75.))] {
            h.append(t, [x; VALUE_COUNT]);
            for sec in [120, 3600] {
                let p = h.plot(44, sec);
                for i in [0, 1, 2] {
                    let axis = scale(i, &cfg, &p);
                    assert_eq!(axis, Some(Range(0., 100.)));
                    assert_eq!(bar_height(axis, None, 4), 0);
                    for (value, height) in [(0., 0), (25., 8), (75., 24), (100., 32)] {
                        assert_eq!(bar_height(axis, Some(value), 4), height);
                    }
                }
            }
        }
    }
    #[test]
    fn traces() {
        let (d, t) = overlay(&[Some(7.), None, Some(12.)], 5, Some(Range(7., 12.)));
        assert_eq!(t, [Some(7.), None, Some(9.5), None, Some(12.)]);
        assert!(d.iter().all(|r| r[1] == 0));
        assert_ne!(d[4][2], 0);
        let (_, t) = overlay(&[Some(50.), Some(65.)], 3, Some(Range(50., 65.)));
        assert_eq!(t, [Some(50.), None, Some(65.)])
    }
    #[test]
    fn header_percentages_have_one_format() {
        let mut h = History::default();
        h.append(0., [Some(12.5); VALUE_COUNT]);
        let mut view = View::new(
            Config::parse("").unwrap(),
            "RTX 5060",
            &json!({"selected":{"disk":"nvme0n1"}}),
            16e9,
        );
        view.frame(&h, 170, 41, 120, [None; 4]);
        let headers: Vec<_> = view
            .lines
            .iter()
            .map(|line| plain(line))
            .filter(|line| line.starts_with('╭'))
            .collect();
        assert_eq!(headers.len(), 6);
        assert!(headers.iter().all(|line| !line.contains('▆')));
        for label in [
            "CPU  12.5%",
            "GPU · RTX 5060  12.5%",
            "RAM bars 12.5%",
            "VRAM dots 100.0%",
            "Disk · NVMe  12.5% busy",
        ] {
            assert!(headers.iter().any(|line| line.contains(label)), "{label}");
        }
    }
    #[test]
    fn memory_units_and_missing_vram() {
        let mut view = View::new(
            Config::parse("memory_unit='GiB'").unwrap(),
            "",
            &json!({}),
            16. * 1073741824.,
        );
        let mut h = History::default();
        let mut v = [None; VALUE_COUNT];
        v[2] = Some(100.);
        v[17] = Some(41.);
        h.append(0., v);
        view.frame(&h, 170, 41, 120, [None; 4]);
        let text = plain(&view.lines.join("\n"));
        assert!(text.contains("RAM 100.0% 16.00 / 16.00 GiB · 41.0°C"));
        assert!(!text.contains("VRAM"));
        let y = view.targets.iter().position(|p| *p == Some(2)).unwrap();
        assert_eq!(view.panel_at((169, y)), Some(2));
        v[18] = Some(8. * 1073741824.);
        v[19] = v[18];
        h.append(1., v);
        for w in [44, 70, 80, 170] {
            view.frame(&h, w, 41, 120, [None; 4]);
            let header = view
                .lines
                .iter()
                .map(|s| plain(s))
                .find(|s| s.contains("RAM bars"))
                .unwrap();
            assert_eq!(len(&header), w);
            assert!(header.contains("VRAM dots 100.0%"));
            if w == 170 {
                assert!(header.contains("8.00 / 8.00 GiB"));
            }
        }
        h.append(2., [None; VALUE_COUNT]);
        view.frame(&h, 170, 41, 120, [None; 4]);
        assert!(view.lines.iter().any(|s| s.contains("VRAM dots —")));
    }
    #[test]
    fn hover_only_changes_reserved_rows() {
        let mut h = History::default();
        h.append(0., [Some(1.); VALUE_COUNT]);
        let mut view = View::new(Config::parse("").unwrap(), "", &json!({}), 16e9);
        let ranks = Rankings::default();
        for height in 16..=45 {
            for w in [44, 80, 170] {
                for seconds in [120, 3600] {
                    view.frame(&h, w, height, seconds, [None; 4]);
                    let first = view.targets.len();
                    assert_eq!(height - first, 2);
                    let panel_height = (height - 2) / 6;
                    let mut cursor = 0;
                    for &panel in &view.cfg.order {
                        if view.panel_at((0, cursor)).is_none() {
                            assert!(plain(&view.lines[cursor]).trim().is_empty());
                            cursor += 1;
                        }
                        let top = plain(&view.lines[cursor]);
                        let bottom = plain(&view.lines[cursor + panel_height - 1]);
                        assert!(top.starts_with('╭') && top.ends_with('╮'));
                        assert!(bottom.starts_with('╰') && bottom.ends_with('╯'));
                        for y in cursor..cursor + panel_height {
                            let right = if panel == 2 { VRAM } else { panel };
                            assert_eq!(view.panel_at((w / 2 - 1, y)), Some(panel));
                            assert_eq!(view.panel_at((w / 2, y)), Some(right));
                            assert_eq!(view.panel_at((w - 1, y)), Some(right));
                        }
                        cursor += panel_height;
                    }
                    assert_eq!(cursor, first);
                    assert_eq!(view.panel_at((0, first)), None);
                    for panel in 0..=VRAM {
                        let lines = view.with_hover(Some(panel), &ranks, "12:01:02", 0.);
                        assert_eq!(&lines[..first], &view.lines[..first]);
                        let footer = lines[first..]
                            .iter()
                            .map(|line| plain(line))
                            .collect::<Vec<_>>();
                        assert!(footer.iter().all(|line| len(line) == w));
                        assert!(footer[0].starts_with("LIVE"));
                        assert!(footer[1].starts_with("TOTAL"));
                        for label in [
                            "−",
                            "+",
                            "r reset",
                            "q quit",
                            if seconds == 120 { "2m" } else { "1h" },
                        ] {
                            assert!(footer.iter().any(|line| line.contains(label)), "{footer:?}");
                        }
                        assert!(footer[0].contains('−') && footer[0].contains('+'));
                        assert!(footer[1].contains("r reset") && footer[1].contains("q quit"));
                    }
                }
            }
        }
    }
    #[test]
    fn claude_windows_keep_distinct_labels_in_compact_layouts() {
        let cfg = Config::parse("[subscriptions]\nenabled=['codex','claude']").unwrap();
        let view = View::new(cfg, "GPU", &json!({}), 16e9);
        let usage = [Some(19.), Some(32.), None, Some(93.)];
        for width in [32, 54, 140] {
            let line = plain(&view.meters(width, usage));
            assert_eq!(len(&line), width);
            assert!(line.contains("weekly") || line.contains("7d"));
            assert!(line.contains("32%") && line.contains("5h") && line.contains("93%"));
        }
        let legacy = plain(&view.meters(140, [None, Some(32.), None, None]));
        assert!(legacy.contains("32%") && legacy.contains("5h") && legacy.contains('—'));
    }
    #[test]
    fn layout_and_pixels() {
        let cfg =
            Config::parse("[subscriptions]\nenabled=['codex','claude','antigravity']").unwrap();
        let mut view = View::new(
            cfg,
            "RTX 5060",
            &json!({"selected":{"disk":"nvme0n1"}}),
            16e9,
        );
        let mut h = History::default();
        for t in 0..3601 {
            let mut v = [Some((t % 100) as f64); VALUE_COUNT];
            v[17] = None;
            v[18] = Some(3e9);
            v[19] = Some(8e9);
            v[2] = Some(50.);
            h.append(t as f64, v)
        }
        for (w, height) in [(44, 16), (70, 23), (170, 41), (242, 72)] {
            for sec in [120, 300, 3600] {
                for n in [1, 150, 3601] {
                    let mut history = History::default();
                    for &(t, v) in h.samples.iter().take(n) {
                        history.append(t, v);
                    }
                    for pixels in [None, Some((11, 25))] {
                        view.cell = pixels;
                        view.frame(
                            &history,
                            w,
                            height,
                            sec,
                            [Some(34.2), None, Some(98.4), Some(77.)],
                        );
                        assert_eq!(view.lines.len(), height);
                        for s in &view.lines {
                            let line = plain(s);
                            assert_eq!(len(&line), w, "{line}")
                        }
                        assert_eq!(
                            view.lines.iter().any(|s| s.contains("\x1bP0;1q")),
                            pixels.is_some()
                        );
                        if w == 170 {
                            let lines = view.lines.iter().map(|l| plain(l)).collect::<Vec<_>>();
                            assert!(lines.iter().any(|l| l.contains("8.00 / 16.00 GB")));
                            assert!(lines.iter().any(|l| l.contains("0 GB")));
                            assert!(
                                lines
                                    .iter()
                                    .any(|l| l.contains("VRAM dots 37.5% 3.00 / 8.00 GB"))
                            );
                            assert!(lines.iter().any(|l| l.contains("3.000 GB")));
                            let network_end = view
                                .targets
                                .iter()
                                .rposition(|&panel| panel == Some(4))
                                .unwrap();
                            assert_eq!(lines[network_end], format!("╰{}╯", "─".repeat(w - 2)));
                            assert!(
                                lines
                                    .iter()
                                    .any(|l| l.contains(" Down ") && l.contains(" Up "))
                            );
                            assert!(
                                lines
                                    .iter()
                                    .any(|l| l.contains("Read ↑") && l.contains("Write ↓"))
                            );
                            assert!(lines[height - 2].starts_with("Codex"));
                            assert!(lines.iter().any(|l| l.contains("Wh")))
                        }
                    }
                }
            }
        }
    }
}
