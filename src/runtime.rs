use super::*;
use crate::{
    config::WINDOWS,
    dashboard::View,
    hardware::monotonic,
    history::History,
    process::{Metrics, Rankings, Sampler},
    subscriptions::Monitor,
};
use std::{
    io::{Read, Write},
    os::{fd::AsRawFd, unix::net::UnixStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Instant,
};
struct Terminal(libc::termios);
impl Terminal {
    fn enter() -> io::Result<Self> {
        let saved = unsafe {
            let mut t = std::mem::zeroed();
            if libc::tcgetattr(0, &mut t) != 0 {
                return Err(io::Error::last_os_error());
            }
            let old = t;
            t.c_lflag &= !(libc::ICANON | libc::ECHO);
            t.c_cc[libc::VMIN] = 1;
            t.c_cc[libc::VTIME] = 0;
            if libc::tcsetattr(0, libc::TCSANOW, &t) != 0 {
                return Err(io::Error::last_os_error());
            }
            Self(old)
        };
        io::stdout()
            .write_all(b"\x1b[?1049h\x1b[?25l\x1b[?7l\x1b[?1003h\x1b[?1006h\x1b[?1004h\x1b[c")?;
        io::stdout().flush()?;
        Ok(saved)
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        unsafe {
            libc::tcsetattr(0, libc::TCSADRAIN, &self.0);
        }
        let _ = io::stdout()
            .write_all(b"\x1b[?1004l\x1b[?1006l\x1b[?1003l\x1b[0m\x1b[?7h\x1b[?25h\x1b[?1049l");
        let _ = io::stdout().flush();
    }
}
fn size() -> (usize, usize, Option<(usize, usize)>) {
    let s: libc::winsize = unsafe {
        let mut s = std::mem::zeroed();
        libc::ioctl(1, libc::TIOCGWINSZ, &mut s);
        s
    };
    let (w, h, x, y) = (
        s.ws_col as usize,
        s.ws_row as usize,
        s.ws_xpixel as usize,
        s.ws_ypixel as usize,
    );
    if w == 0 || h == 0 {
        return (80, 24, None);
    }
    let cell = (x.is_multiple_of(w)
        && y.is_multiple_of(h)
        && (2..=64).contains(&(x / w))
        && (4..=128).contains(&(y / h)))
    .then_some((x / w, y / h));
    (w, h.min(1024), cell)
}
#[derive(Debug, PartialEq)]
enum Action {
    Quit,
    Reset,
    Zoom(bool),
    Mouse(Option<(usize, usize)>),
    Sixel,
}
fn events(bytes: &mut Vec<u8>) -> Vec<Action> {
    let mut out = vec![];
    let mut pos = 0;
    while pos < bytes.len() {
        let b = bytes[pos];
        if b != 27 {
            pos += 1;
            match b {
                b'q' | b'Q' => out.push(Action::Quit),
                b'r' | b'R' => out.push(Action::Reset),
                b'+' | b'=' | b'-' => out.push(Action::Zoom(b == b'-')),
                _ => (),
            }
            continue;
        }
        let rest = &bytes[pos..];
        if rest.len() == 1 {
            break;
        }
        if rest[1] != b'[' {
            pos += 1;
            continue;
        }
        let Some(end) = rest[2..]
            .iter()
            .position(|b| (64..=126).contains(b))
            .map(|k| k + 2)
        else {
            if rest.len() < 64 {
                break;
            }
            pos += 1;
            continue;
        };
        let params = std::str::from_utf8(&rest[2..end]).unwrap_or("");
        match rest[end] {
            b'c' if params
                .strip_prefix('?')
                .is_some_and(|s| s.split(';').any(|k| k == "4")) =>
            {
                out.push(Action::Sixel)
            }
            b'O' => out.push(Action::Mouse(None)),
            b'm' | b'M' if params.starts_with('<') => {
                let parts: Vec<_> = params[1..].split(';').map(str::parse::<usize>).collect();
                if let [Ok(_), Ok(x), Ok(y)] = parts.as_slice()
                    && *x > 0
                    && *y > 0
                {
                    out.push(Action::Mouse(Some((x - 1, y - 1))))
                }
            }
            _ => (),
        }
        pos += end + 1;
    }
    bytes.drain(..pos);
    out
}
fn zoom(index: usize, longer: bool) -> usize {
    if longer {
        (index + 1).min(WINDOWS.len() - 1)
    } else {
        index.saturating_sub(1)
    }
}
struct Sample {
    gpu_model: Option<String>,
    generation: usize,
    start: f64,
    end: f64,
    values: Values,
    metrics: Metrics,
    factor: f64,
    usage: [Num; 4],
    time: String,
}
fn work(
    config: Config,
    init: mpsc::Sender<View>,
    tx: mpsc::SyncSender<Sample>,
    mut notify: UnixStream,
    reset: mpsc::Receiver<usize>,
) {
    let mut hw = Hardware::discover(&config.data["hardware"], Path::new("/sys"));
    let mut monitor = Monitor::default();
    let view = View::new(config.clone(), &hw.model, &hw.info, hw.mem_total);
    if init.send(view).is_err() {
        return;
    }
    let mut generation = 0;
    let mut check_gpu = monotonic() + 5.;
    'reset: loop {
        let mut old = hw.counters();
        let mut sampler = Sampler::start(None);
        if hw.vendor == "Intel" {
            hw.gpu();
        }
        let mut deadline = old.time + 0.2;
        loop {
            match reset.recv_timeout(Duration::from_secs_f64((deadline - monotonic()).max(0.))) {
                Ok(id) => {
                    generation = id;
                    continue 'reset;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                _ => (),
            }
            let mut gpu_model = None;
            if monotonic() >= check_gpu {
                check_gpu = monotonic() + 5.;
                if hw.refresh_gpu(&config.data["hardware"], Path::new("/sys")) {
                    gpu_model = Some(hw.model.clone());
                }
            }
            let new = hw.counters();
            let v = hw.sample(&old, &new);
            let (metrics, factor) =
                sampler.sample(&mut hw, new.ticks - old.ticks, new.time - old.time, &v);
            monitor.update(&config, new.time);
            let data = Sample {
                gpu_model,
                generation,
                start: old.time,
                end: new.time,
                values: v,
                metrics,
                factor,
                usage: monitor.values,
                time: chrono::Local::now().format("%H:%M:%S").to_string(),
            };
            if tx.send(data).is_err() || notify.write_all(&[1]).is_err() {
                return;
            }
            deadline = new.time + 1.;
            old = new;
        }
    }
}
pub fn run(config: Config) -> io::Result<()> {
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        signal_hook::flag::register(signal, stop.clone())?;
    }
    let _term = Terminal::enter()?;
    let (mut reader, writer) = UnixStream::pair()?;
    let (tx, rx) = mpsc::sync_channel(2);
    let (send, recv) = mpsc::channel();
    let (init, info) = mpsc::channel();
    let mut index = config.zoom;
    std::thread::spawn(move || work(config, init, tx, writer, recv));
    let mut view = info.recv().map_err(io::Error::other)?;
    let mut history = History::default();
    let mut ranks = Rankings::default();
    let mut previous: Vec<String> = vec![];
    let mut dirty = true;
    let mut mouse = None;
    let mut usage = [None; 4];
    let mut stamp = String::new();
    let mut generation = 0;
    let mut pixels = false;
    let mut dims = size();
    let mut pending = Vec::new();
    let mut until = Instant::now();
    let mut last = None;
    while !stop.load(Ordering::Relaxed) {
        let current = size();
        if current != dims {
            dims = current;
            mouse = None;
            previous.clear();
            dirty = true
        }
        let (w, h, cell) = dims;
        if let Some(&(end, _)) = history.samples.back() {
            if dirty {
                view.cell = if pixels { cell } else { None };
                view.frame(&history, w, h, WINDOWS[index] * 60, usage);
            }
            let over = mouse
                .and_then(|point| view.panel_at(point))
                .filter(|_| Instant::now() >= until);
            if dirty || last != over {
                let lines = view.with_hover(over, &ranks, &stamp, end);
                let mut buf = String::new();
                for (i, s) in lines.iter().enumerate() {
                    if previous.get(i) != Some(s) {
                        buf += &format!("\x1b[{}H{s}", i + 1)
                    }
                }
                if !buf.is_empty() {
                    let mut stdout = io::stdout().lock();
                    write!(
                        stdout,
                        "\x1b[?2026h{}{buf}\x1b[0m\x1b[?2026l",
                        if previous.is_empty() { "\x1b[2J" } else { "" }
                    )?;
                    stdout.flush()?;
                }
                previous = lines;
                dirty = false;
                last = over;
            }
        }
        let mut fds = [0, reader.as_raw_fd()].map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        });
        let mut wait = 250;
        if let Some(dt) = until.checked_duration_since(Instant::now()) {
            wait = wait.min(dt.as_millis() as i32 + 1)
        }
        if pending == [27] {
            wait = 30
        }
        let rc = unsafe { libc::poll(fds.as_mut_ptr(), 2, wait) };
        if rc < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        if rc == 0 && pending == [27] {
            break;
        }
        if fds[1].revents != 0 {
            reader.read_exact(&mut [0])?;
            let s = rx.recv().map_err(io::Error::other)?;
            if let Some(model) = s.gpu_model {
                view.set_gpu_model(&model);
            }
            if s.generation == generation {
                history.append(s.end, s.values);
                ranks.push(s.start, s.end, s.metrics, s.factor);
                usage = s.usage;
                stamp = s.time;
                dirty = true;
            }
        }
        if fds[0].revents != 0 {
            let mut input = [0u8; 4096];
            let n = io::stdin().read(&mut input)?;
            if n == 0 {
                break;
            }
            pending.extend_from_slice(&input[..n]);
            for action in events(&mut pending) {
                match action {
                    Action::Quit => return Ok(()),
                    Action::Mouse(p) => mouse = p,
                    Action::Sixel => {
                        pixels = true;
                        dirty = true
                    }
                    Action::Reset => {
                        generation += 1;
                        send.send(generation).map_err(io::Error::other)?;
                        history.samples.clear();
                        ranks = Rankings::default();
                        dirty = true
                    }
                    Action::Zoom(longer) => {
                        index = zoom(index, longer);
                        if mouse.and_then(|point| view.panel_at(point)).is_some() {
                            until = Instant::now() + Duration::from_secs(3)
                        }
                        dirty = true;
                    }
                }
            }
        }
    }
    Ok(())
}
#[test]
fn mouse_and_capabilities() {
    let mut pending = b"R\x1b[<35;11;3M\x1b[<35;".to_vec();
    assert_eq!(
        events(&mut pending),
        [Action::Reset, Action::Mouse(Some((10, 2)))]
    );
    pending.extend_from_slice(b"25;2M\x1b[Oq\x1b[?64;42c\x1b[?62;4;22c");
    assert_eq!(
        events(&mut pending),
        [
            Action::Mouse(Some((24, 1))),
            Action::Mouse(None),
            Action::Quit,
            Action::Sixel
        ]
    );
    assert_eq!(WINDOWS, [2, 5, 15, 30, 60]);
    for i in 0..WINDOWS.len() {
        assert_eq!(zoom(i, true), (i + 1).min(4));
        assert_eq!(zoom(i, false), i.saturating_sub(1));
    }
}
