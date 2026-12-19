//! Bionic dnsproxyd getaddrinfo subset for explicitly networked framework runs.
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, ToSocketAddrs};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

const IO_TIMEOUT: Duration = Duration::from_secs(2);
/// Upper bound on a single query, matching the historical 1 KiB cap.
const MAX_QUERY: usize = 1024;
/// Upper bound on emitted addrinfo records per response.
const MAX_RESULTS: usize = 64;
/// Upper bound on concurrently served connections.
const MAX_HANDLERS: usize = 32;

const AF_INET: i32 = 2;
const AF_INET6: i32 = 10;
const AI_PASSIVE: i32 = 0x0001;
const AI_NUMERICHOST: i32 = 0x0004;
const SOCK_STREAM: i32 = 1;
const SOCK_DGRAM: i32 = 2;
const IPPROTO_TCP: i32 = 6;
const IPPROTO_UDP: i32 = 17;

pub struct Proxy {
    path: PathBuf,
    stop: mpsc::Sender<()>,
}

impl Proxy {
    pub fn start(dir: &Path) -> Result<Self, String> {
        let path = dir.join("dnsproxyd");
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).map_err(|e| format!("bind dnsproxyd: {e}"))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let (stop, rx) = mpsc::channel();
        let inflight = Arc::new(AtomicUsize::new(0));
        let workers = Arc::clone(&inflight);
        std::thread::spawn(move || loop {
            if !matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                break;
            }
            match listener.accept() {
                Ok((client, _)) => {
                    let active = workers.fetch_add(1, Ordering::AcqRel);
                    if active < MAX_HANDLERS {
                        let guard = Arc::clone(&workers);
                        std::thread::spawn(move || {
                            serve(client);
                            guard.fetch_sub(1, Ordering::AcqRel);
                        });
                    } else {
                        workers.fetch_sub(1, Ordering::AcqRel);
                        // Bounded: shed load instead of stalling the accept loop.
                        reject(client);
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    match rx.recv_timeout(Duration::from_millis(10)) {
                        Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        });
        Ok(Self { path, stop })
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        let _ = std::fs::remove_file(&self.path);
    }
}

fn serve(mut client: UnixStream) {
    let _ = client.set_read_timeout(Some(IO_TIMEOUT));
    let _ = client.set_write_timeout(Some(IO_TIMEOUT));
    let response = match read_query(&mut client) {
        Some(query) => resolve(&query).unwrap_or_else(error_response),
        None => error_response(),
    };
    let _ = client.write_all(&response);
    let _ = client.flush();
    let _ = client.shutdown(Shutdown::Both);
}

fn reject(mut client: UnixStream) {
    let _ = client.set_write_timeout(Some(Duration::from_millis(200)));
    let _ = client.write_all(&error_response());
}

fn error_response() -> Vec<u8> {
    b"401\0\0\0\0\0".to_vec()
}

fn read_query(stream: &mut UnixStream) -> Option<Vec<u8>> {
    let deadline = Instant::now() + IO_TIMEOUT;
    let mut buf = [0; MAX_QUERY];
    let mut used = 0;
    while used < MAX_QUERY {
        stream
            .set_read_timeout(Some(deadline.checked_duration_since(Instant::now())?))
            .ok()?;
        let n = stream.read(&mut buf[used..]).ok()?;
        if n == 0 {
            return None;
        }
        if let Some(end) = buf[used..used + n].iter().position(|b| *b == 0) {
            return Some(buf[..used + end].to_vec());
        }
        used += n;
    }
    None
}

fn resolve(query: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(query).ok()?;
    let mut fields = text.split_ascii_whitespace();
    if fields.next()? != "getaddrinfo" {
        return None;
    }
    let host = fields.next()?;
    let port = parse_port(fields.next()?)?;
    let flags = flag(fields.next()?)?;
    let family = flag(fields.next()?)?;
    let socktype = flag(fields.next()?)?;
    let proto = flag(fields.next()?)?;
    // Any trailing netcontext_flags field is accepted and ignored.

    let addrs = collect_addrs(host, port, family, flags);
    let variants = proto_variants(socktype, proto);
    if addrs.is_empty() || variants.is_empty() {
        return None;
    }

    let mut out = b"222\0".to_vec();
    let mut emitted = 0usize;
    'records: for addr in addrs {
        let af = if addr.is_ipv4() { AF_INET } else { AF_INET6 };
        for &(kind, proto) in &variants {
            if emitted >= MAX_RESULTS {
                break 'records;
            }
            emitted += 1;
            emit(&mut out, addr, flags, af, kind, proto);
        }
    }
    if emitted == 0 {
        return None;
    }
    out.extend(0i32.to_be_bytes()); // zero iteration terminates the list
    Some(out)
}

fn flag(field: &str) -> Option<i32> {
    Some(field.parse::<i32>().ok()?.max(0))
}

fn parse_port(field: &str) -> Option<u16> {
    match field {
        "^" => Some(0),
        "http" => Some(80),
        "https" => Some(443),
        "domain" | "dns" => Some(53),
        other => other.parse::<u16>().ok(),
    }
}

/// Applies `hints.ai_family`, `ai_flags` (AI_NUMERICHOST/AI_PASSIVE) and the
/// NULL host marker `^`, then deduplicates addresses in resolver order.
fn collect_addrs(host: &str, port: u16, family: i32, flags: i32) -> Vec<SocketAddr> {
    let mut addrs: Vec<SocketAddr> = Vec::new();
    let push = |candidate: SocketAddr, addrs: &mut Vec<SocketAddr>| {
        if addrs.len() >= MAX_RESULTS {
            return;
        }
        let family_ok = match family {
            0 => true,
            AF_INET => candidate.is_ipv4(),
            AF_INET6 => candidate.is_ipv6(),
            _ => false,
        };
        if family_ok && !addrs.iter().any(|seen| seen.ip() == candidate.ip()) {
            addrs.push(candidate);
        }
    };

    if host == "^" {
        let passive = flags & AI_PASSIVE != 0;
        let v4 = if passive {
            Ipv4Addr::UNSPECIFIED
        } else {
            Ipv4Addr::LOCALHOST
        };
        let v6 = if passive {
            Ipv6Addr::UNSPECIFIED
        } else {
            Ipv6Addr::LOCALHOST
        };
        push(SocketAddr::new(IpAddr::V4(v4), port), &mut addrs);
        push(SocketAddr::new(IpAddr::V6(v6), port), &mut addrs);
        return addrs;
    }

    // Numeric literals never touch the resolver; AI_NUMERICHOST forbids it.
    if let Ok(ip) = host.parse::<IpAddr>() {
        push(SocketAddr::new(ip, port), &mut addrs);
        return addrs;
    }
    if flags & AI_NUMERICHOST != 0 {
        return addrs;
    }

    if let Ok(resolved) = (host, port).to_socket_addrs() {
        for candidate in resolved {
            if addrs.len() >= MAX_RESULTS {
                break;
            }
            push(candidate, &mut addrs);
        }
    }
    addrs
}

/// Maps `hints.ai_socktype`/`ai_protocol` onto the (socktype, protocol) pairs
/// that a response may advertise; an inconsistent pair yields no results.
fn proto_variants(socktype: i32, proto: i32) -> Vec<(i32, i32)> {
    match (socktype, proto) {
        (0, 0) => vec![(SOCK_STREAM, IPPROTO_TCP), (SOCK_DGRAM, IPPROTO_UDP)],
        (0, IPPROTO_TCP) => vec![(SOCK_STREAM, IPPROTO_TCP)],
        (0, IPPROTO_UDP) => vec![(SOCK_DGRAM, IPPROTO_UDP)],
        (SOCK_STREAM, 0 | IPPROTO_TCP) => vec![(SOCK_STREAM, IPPROTO_TCP)],
        (SOCK_DGRAM, 0 | IPPROTO_UDP) => vec![(SOCK_DGRAM, IPPROTO_UDP)],
        _ => Vec::new(),
    }
}

fn emit(out: &mut Vec<u8>, addr: SocketAddr, flags: i32, af: i32, kind: i32, proto: i32) {
    let addrlen: i32 = if af == AF_INET { 16 } else { 28 };
    // The proxy header uses network byte order, sockaddr uses Android's native layout.
    for field in [1, flags, af, kind, proto, addrlen] {
        out.extend(field.to_be_bytes());
    }
    out.extend((af as u16).to_le_bytes());
    out.extend(addr.port().to_be_bytes());
    match addr {
        SocketAddr::V4(v) => {
            out.extend(v.ip().octets());
            out.extend([0; 8]);
        }
        SocketAddr::V6(v) => {
            out.extend(v.flowinfo().to_be_bytes());
            out.extend(v.ip().octets());
            out.extend(v.scope_id().to_le_bytes());
        }
    }
    out.extend(0i32.to_be_bytes()); // empty canonical name length
}
