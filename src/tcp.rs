//! Linux inet_diag_req_v2 and tcp_info. Never store addresses.
use super::*;
use crate::process::{Key, Snapshot};
use std::collections::{HashMap, HashSet};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::Instant;

const TCP_TIME: Duration = Duration::from_millis(25);
const MAX_MESSAGES: usize = 2048;
const MAX_DATAGRAMS: usize = 128;
const MAX_DIRECTORIES: usize = 512;
const MAX_LINKS: usize = 8192;
const RETRY_SECONDS: f64 = 10.;

// One budget spans both address families, cache checks and owner discovery.
// Charge attempts, including filtered records, duplicate cookies and errors.
struct Budget {
    deadline: Instant,
    datagrams: usize,
    messages: usize,
    directories: usize,
    links: usize,
}
impl Budget {
    fn new() -> Self {
        Self {
            deadline: Instant::now() + TCP_TIME,
            datagrams: MAX_DATAGRAMS,
            messages: MAX_MESSAGES,
            directories: MAX_DIRECTORIES,
            links: MAX_LINKS,
        }
    }
    fn remaining(&self) -> io::Result<Duration> {
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|t| !t.is_zero())
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }
}
fn charge(left: &mut usize) -> io::Result<()> {
    *left = left.checked_sub(1).ok_or(io::ErrorKind::QuotaExceeded)?;
    Ok(())
}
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
// Return true only on an explicit successful NLMSG_DONE.
fn parse_packet(
    mut packet: &[u8],
    family: i32,
    out: &mut Sockets,
    budget: &mut Budget,
) -> io::Result<bool> {
    while !packet.is_empty() {
        budget.remaining()?;
        if packet.len() < 16 {
            return Err(invalid());
        }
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
            3 => return Ok(true),
            20 => {
                charge(&mut budget.messages)?;
                record(&packet[16..len], out)?;
            }
            _ => return Err(invalid()),
        }
        packet = packet.get(len.next_multiple_of(4)..).unwrap_or_default();
    }
    Ok(false)
}
pub fn snapshot() -> io::Result<Sockets> {
    dump(&mut Budget::new())
}
fn dump(budget: &mut Budget) -> io::Result<Sockets> {
    let mut out = HashMap::new();
    // SAFETY: owned Linux socket, fixed-size request, receive buffer and sockaddr.
    unsafe {
        let fd = libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_RAW | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            4,
        );
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let socket = OwnedFd::from_raw_fd(fd);
        let fd = socket.as_raw_fd();
        let mut buf = vec![0u8; 65536];
        for family in [libc::AF_INET, libc::AF_INET6] {
            budget.remaining()?;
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
            loop {
                charge(&mut budget.datagrams)?;
                let mut poll = libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                };
                let ms = budget.remaining()?.as_millis() as i32;
                if libc::poll(&mut poll, 1, ms) != 1 {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                budget.remaining()?;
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
                if parse_packet(&buf[..n as usize], family, &mut out, budget)? {
                    break;
                }
            }
        }
    }
    budget.remaining()?;
    Ok(out)
}
#[derive(Default)]
pub struct Traffic {
    previous: Option<Sockets>,
    owners: HashMap<u64, (Key, PathBuf)>,
    recent: HashSet<u32>,
    retry: HashMap<u64, f64>,
    retry_at: f64,
}
impl Traffic {
    pub fn measure(&mut self, ps: &Snapshot, now: f64) -> Option<HashMap<u32, u64>> {
        self.measure_with(ps, now, Path::new("/proc"), dump)
    }
    fn measure_with(
        &mut self,
        ps: &Snapshot,
        now: f64,
        root: &Path,
        read: impl FnOnce(&mut Budget) -> io::Result<Sockets>,
    ) -> Option<HashMap<u32, u64>> {
        if now < self.retry_at {
            return None;
        }
        let mut budget = Budget::new();
        // Never delegate to ss -p: its descriptor traversal and buffered
        // output would bypass the limits precisely when the host is busy.
        let result = read(&mut budget).and_then(|s| self.account(ps, now, s, root, &mut budget));
        match result {
            Ok(value) if budget.remaining().is_ok() => value,
            _ => {
                *self = Self {
                    retry_at: now + RETRY_SECONDS,
                    ..Self::default()
                };
                None
            }
        }
    }
    fn account(
        &mut self,
        ps: &Snapshot,
        now: f64,
        s: Sockets,
        root: &Path,
        budget: &mut Budget,
    ) -> io::Result<Option<HashMap<u32, u64>>> {
        let Some(old) = self.previous.replace(s) else {
            return Ok(None);
        };
        let sockets = self.previous.as_ref().unwrap();
        self.owners.retain(|c, _| sockets.contains_key(c));
        self.retry
            .retain(|c, t| *t > now && sockets.contains_key(c));
        let mut missing = HashMap::new();
        let mut amounts = HashMap::new();
        for (&cookie, &(inode, rx, tx)) in sockets {
            budget.remaining()?;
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
            {
                charge(&mut budget.links)?;
                if fs::read_link(path).is_ok_and(|v| v == link) {
                    *amounts.entry(key.pid).or_default() += delta;
                    continue;
                }
            }
            self.owners.remove(&cookie);
            missing.insert(link, (cookie, delta));
        }
        if !missing.is_empty() {
            self.recent.retain(|pid| ps.contains_key(pid));
            let mut pids: Vec<_> = ps.keys().copied().collect();
            pids.sort_unstable_by_key(|id| !self.recent.contains(id));
            for pid in pids {
                budget.remaining()?;
                charge(&mut budget.directories)?;
                let Ok(fds) = fs::read_dir(root.join(pid.to_string()).join("fd")) else {
                    continue;
                };
                for fd in fds {
                    budget.remaining()?;
                    charge(&mut budget.links)?;
                    let Ok(fd) = fd else { continue };
                    let path = fd.path();
                    if let Ok(target) = fs::read_link(&path)
                        && let Some((c, d)) = missing.remove(&target)
                    {
                        self.recent.insert(pid);
                        self.owners.insert(c, (ps[&pid].key.clone(), path));
                        *amounts.entry(pid).or_default() += d;
                        if missing.is_empty() {
                            return Ok(Some(amounts));
                        }
                    }
                }
            }
            for (c, _) in missing.values() {
                self.retry.insert(*c, now + 5.);
            }
        }
        Ok(Some(amounts))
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

#[test]
fn shared_deadline_and_message_cap_include_filtered_rows() {
    // Loopback is filtered from results but still costs a record.
    let mut packet = [0u8; 88];
    packet[..4].copy_from_slice(&88u32.to_ne_bytes());
    packet[4..6].copy_from_slice(&20u16.to_ne_bytes());
    let mut budget = Budget::new();
    budget.deadline = Instant::now() + Duration::from_secs(5);
    let mut out = Sockets::new();
    for family in [libc::AF_INET, libc::AF_INET6] {
        packet[8..12].copy_from_slice(&family.to_ne_bytes());
        packet[16] = family as u8;
        for _ in 0..MAX_MESSAGES / 2 {
            assert!(!parse_packet(&packet, family, &mut out, &mut budget).unwrap());
        }
    }
    assert!(out.is_empty());
    assert_eq!(
        parse_packet(&packet, libc::AF_INET6, &mut out, &mut budget)
            .unwrap_err()
            .kind(),
        io::ErrorKind::QuotaExceeded
    );
    budget.deadline = Instant::now();
    assert_eq!(
        parse_packet(&packet, libc::AF_INET6, &mut out, &mut budget)
            .unwrap_err()
            .kind(),
        io::ErrorKind::TimedOut
    );
}

#[test]
fn overload_discards_deltas_and_retries_after_cooldown() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ps = Snapshot::from([(1, process::test_counter(1))]);
    let fd = root.join("1/fd");
    fs::create_dir_all(&fd).unwrap();
    std::os::unix::fs::symlink("socket:[77]", fd.join("3")).unwrap();
    let mut t = Traffic::default();
    let sockets = |n| Ok(Sockets::from([(1, (77, n, 0))]));
    let sample = |t: &mut Traffic, time, n| t.measure_with(&ps, time, root, |_| sockets(n));
    assert!(sample(&mut t, 0., 10).is_none());
    assert_eq!(sample(&mut t, 1., 15).unwrap()[&1], 5);
    // Cached link checks consume the very same budget as new lookups.
    assert!(
        t.measure_with(&ps, 2., root, |b| {
            b.links = 0;
            sockets(25)
        })
        .is_none()
    );
    assert!(t.previous.is_none() && t.owners.is_empty());
    assert!(
        t.measure_with(&ps, 11., root, |_| panic!("premature retry"))
            .is_none()
    );
    assert!(sample(&mut t, 12., 1000).is_none());
    assert_eq!(sample(&mut t, 13., 1003).unwrap()[&1], 3);
}

#[test]
fn owner_walk_has_global_caps() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ps: Snapshot = (1..=513)
        .map(|id| (id, process::test_counter(id)))
        .collect();
    let mut b = Budget::new();
    b.deadline = Instant::now() + Duration::from_secs(10);
    let mut t = Traffic::default();
    let s = |n| Sockets::from([(1, (99, n, 0))]);
    t.account(&ps, 0., s(0), root, &mut b).unwrap();
    assert_eq!(
        t.account(&ps, 1., s(1), root, &mut b).unwrap_err().kind(),
        io::ErrorKind::QuotaExceeded
    );
    assert_eq!(b.directories, 0);
    let fd = root.join("1/fd");
    fs::create_dir_all(&fd).unwrap();
    for n in 0..MAX_LINKS + 100 {
        std::os::unix::fs::symlink("socket:[42]", fd.join(n.to_string())).unwrap();
    }
    let ps = Snapshot::from([(1, process::test_counter(1))]);
    let mut b = Budget::new();
    b.deadline = Instant::now() + Duration::from_secs(10);
    assert_eq!(
        t.account(&ps, 2., s(2), root, &mut b).unwrap_err().kind(),
        io::ErrorKind::QuotaExceeded
    );
    assert_eq!(b.links, 0);
}
