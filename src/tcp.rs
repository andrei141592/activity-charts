//! Linux inet_diag_req_v2 and tcp_info. Never store addresses.
use super::*;
use crate::process::{Key, Snapshot};
use std::collections::{HashMap, HashSet};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
type Sockets = HashMap<u64, (u32, u64, u64)>;
fn word(a: &[u8], i: usize) -> u32 {
    u32::from_ne_bytes(a[i..i + 4].try_into().unwrap())
}
fn long(a: &[u8], i: usize) -> u64 {
    u64::from_ne_bytes(a[i..i + 8].try_into().unwrap())
}
fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}
fn record(a: &[u8], out: &mut Sockets) -> io::Result<()> {
    if a.len() < 72 {
        return Err(invalid());
    }
    let ip = &a[8..24];
    let inode = word(a, 68);
    if inode == 0
        || if a[0] == 2 {
            ip[0] == 127
        } else {
            ip == std::net::Ipv6Addr::LOCALHOST.octets()
                || ip[..10] == [0; 10] && ip[10..13] == [255, 255, 127]
        }
    {
        return Ok(());
    }
    let mut i = 72;
    while i + 4 <= a.len() {
        let n = u16::from_ne_bytes([a[i], a[i + 1]]) as usize;
        if n < 4 || i + n > a.len() {
            return Err(invalid());
        }
        if u16::from_ne_bytes([a[i + 2], a[i + 3]]) == 2 {
            if n < 212 {
                return Err(invalid());
            }
            out.insert(long(a, 44), (inode, long(a, i + 132), long(a, i + 204)));
            return Ok(());
        }
        i += n.next_multiple_of(4)
    }
    Ok(())
}
pub fn snapshot() -> io::Result<Sockets> {
    let mut out = HashMap::new();
    // SAFETY: owned Linux socket, fixed-size request, receive buffer and sockaddr.
    unsafe {
        let fd = libc::socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, 4);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let socket = OwnedFd::from_raw_fd(fd);
        let fd = socket.as_raw_fd();
        let mut buf = vec![0u8; 65536];
        for family in [libc::AF_INET, libc::AF_INET6] {
            let mut req = [0u8; 72];
            req[..4].copy_from_slice(&72u32.to_ne_bytes());
            req[4..6].copy_from_slice(&20u16.to_ne_bytes());
            req[6..8].copy_from_slice(&0x301u16.to_ne_bytes());
            req[8..12].copy_from_slice(&family.to_ne_bytes());
            req[16..20].copy_from_slice(&[family as u8, 6, 2, 0]);
            req[20..24].copy_from_slice(&2u32.to_ne_bytes());
            if libc::send(fd, req.as_ptr().cast(), req.len(), 0) != 72 {
                return Err(io::Error::last_os_error());
            }
            'packets: loop {
                let mut poll = libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                };
                if libc::poll(&mut poll, 1, 250) != 1 {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                let mut addr: libc::sockaddr_nl = std::mem::zeroed();
                let mut size = std::mem::size_of_val(&addr) as u32;
                let n = libc::recvfrom(
                    fd,
                    buf.as_mut_ptr().cast(),
                    buf.len(),
                    libc::MSG_TRUNC | libc::MSG_DONTWAIT,
                    (&raw mut addr).cast(),
                    &mut size,
                );
                if n < 16 || n as usize > buf.len() || addr.nl_pid != 0 {
                    return Err(invalid());
                }
                let mut packet = &buf[..n as usize];
                while packet.len() >= 16 {
                    let len = word(packet, 0) as usize;
                    let kind = u16::from_ne_bytes([packet[4], packet[5]]);
                    if len < 16
                        || len > packet.len()
                        || word(packet, 8) != family as u32
                        || u16::from_ne_bytes([packet[6], packet[7]]) & 16 != 0
                    {
                        return Err(invalid());
                    }
                    match kind {
                        2 => return Err(invalid()),
                        3 if len >= 20 && word(packet, 16) != 0 => return Err(invalid()),
                        3 => break 'packets,
                        20 => record(&packet[16..len], &mut out)?,
                        _ => (),
                    }
                    packet = packet.get(len.next_multiple_of(4)..).unwrap_or_default();
                }
            }
        }
    }
    Ok(out)
}
#[derive(Default)]
pub struct Traffic {
    previous: Option<Sockets>,
    owners: HashMap<u64, (Key, PathBuf)>,
    recent: HashSet<u32>,
    retry: HashMap<u64, f64>,
    fallback_until: f64,
    ss: Option<HashMap<(Key, String), u64>>,
}
impl Traffic {
    pub fn measure(&mut self, ps: &Snapshot, now: f64) -> Option<HashMap<u32, u64>> {
        if now >= self.fallback_until {
            if let Ok(s) = snapshot() {
                self.ss = None;
                return self.account(ps, now, s);
            }
            self.previous = None;
            self.fallback_until = now + 30.;
        }
        let old = self.ss.take();
        let output = hardware::command("0.3", &["ss", "-tinpHeO", "state", "established"])?;
        let mut curr = HashMap::new();
        let mut amounts = HashMap::new();
        for l in output.lines() {
            let Some(addr) = l.split_whitespace().nth(2) else {
                continue;
            };
            if ["127.", "[::1]", "[::ffff:127."]
                .iter()
                .any(|k| addr.starts_with(k))
            {
                continue;
            }
            let field = |key: &str| {
                l.split_once(key)?
                    .1
                    .split(|c: char| !c.is_ascii_hexdigit())
                    .next()
            };
            let Some(pid) = field("pid=").and_then(|v| v.parse::<u32>().ok()) else {
                continue;
            };
            let (Some(p), Some(id)) = (ps.get(&pid), field("sk:")) else {
                continue;
            };
            let key = (p.key.clone(), id.to_owned());
            let total = ["bytes_sent:", "bytes_received:"]
                .iter()
                .filter_map(|s| field(s)?.parse::<u64>().ok())
                .sum::<u64>();
            if let Some(before) = old.as_ref().and_then(|m| m.get(&key)) {
                *amounts.entry(pid).or_default() += total.saturating_sub(*before)
            }
            curr.insert(key, total);
        }
        self.ss = Some(curr);
        old.map(|_| amounts)
    }
    fn account(&mut self, ps: &Snapshot, now: f64, s: Sockets) -> Option<HashMap<u32, u64>> {
        let old = self.previous.replace(s)?;
        let sockets = self.previous.as_ref()?;
        self.owners.retain(|c, _| sockets.contains_key(c));
        self.retry
            .retain(|c, t| *t > now && sockets.contains_key(c));
        let mut missing = HashMap::new();
        let mut amounts = HashMap::new();
        for (&cookie, &(inode, rx, tx)) in sockets {
            let Some(&(i, a, b)) = old.get(&cookie) else {
                continue;
            };
            let delta = rx.saturating_sub(a) + tx.saturating_sub(b);
            if i != inode || delta == 0 || self.retry.contains_key(&cookie) {
                continue;
            }
            let link = PathBuf::from(format!("socket:[{inode}]"));
            if let Some((key, path)) = self.owners.get(&cookie)
                && ps.get(&key.pid).is_some_and(|p| &p.key == key)
                && fs::read_link(path).is_ok_and(|v| v == link)
            {
                *amounts.entry(key.pid).or_default() += delta;
                continue;
            }
            self.owners.remove(&cookie);
            missing.insert(link, (cookie, delta));
        }
        if !missing.is_empty() {
            self.recent.retain(|pid| ps.contains_key(pid));
            let mut pids: Vec<_> = ps.keys().copied().collect();
            pids.sort_unstable_by_key(|id| !self.recent.contains(id));
            for pid in pids {
                let Ok(fds) = fs::read_dir(format!("/proc/{pid}/fd")) else {
                    continue;
                };
                for fd in fds.flatten() {
                    let path = fd.path();
                    if let Ok(target) = fs::read_link(&path)
                        && let Some((c, d)) = missing.remove(&target)
                    {
                        self.recent.insert(pid);
                        self.owners.insert(c, (ps[&pid].key.clone(), path));
                        *amounts.entry(pid).or_default() += d;
                        if missing.is_empty() {
                            return Some(amounts);
                        }
                    }
                }
            }
            for (c, _) in missing.values() {
                self.retry.insert(*c, now + 5.);
            }
        }
        Some(amounts)
    }
}
#[test]
fn counters() {
    let mut a = [0u8; 284];
    a[0] = 2;
    a[68..72].copy_from_slice(&1u32.to_ne_bytes());
    a[72..74].copy_from_slice(&212u16.to_ne_bytes());
    a[74..76].copy_from_slice(&2u16.to_ne_bytes());
    a[204..212].copy_from_slice(&11u64.to_ne_bytes());
    a[276..].copy_from_slice(&22u64.to_ne_bytes());
    let mut s = Sockets::new();
    record(&a, &mut s).unwrap();
    assert_eq!(s[&0], (1, 11, 22));
    s.clear();
    a[8] = 127;
    record(&a, &mut s).unwrap();
    assert!(s.is_empty());
    a[8] = 1;
    assert!(record(&a[..200], &mut s).is_err())
}
