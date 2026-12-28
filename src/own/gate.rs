use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddrV4, TcpStream};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::sites::{Asked, Hello, Near, Outside, PORT, Refused, Why, asked, hello};

pub const NAME: &str = "gate";
const AT_ONCE: usize = 32;
const LARGEST_HEAD: u64 = 8 << 10;
const MOST_ADDRESSES: usize = 3;
const PATIENCE: Duration = Duration::from_secs(10);
const PAUSE: Duration = Duration::from_millis(50);
const STACK: usize = 256 << 10;
const OPEN: &[u8] = b"HTTP/1.1 200 Connected\r\n\r\n";
const WRONG_NAME: [u8; 7] = [21, 3, 3, 0, 2, 2, 112];

struct Line {
    number: u64,
    client: Arc<UnixStream>,
    server: Option<Arc<TcpStream>>,
}

#[derive(Default)]
struct State {
    is_closed: bool,
    last: u64,
    lines: Vec<Line>,
    refused: Refused,
}

struct Shared {
    sites: Vec<String>,
    outside: Arc<dyn Outside>,
    state: Mutex<State>,
    changed: Condvar,
}

pub struct Gate {
    shared: Arc<Shared>,
    place: PathBuf,
    _folder: File,
}

struct Turn {
    shared: Arc<Shared>,
    number: u64,
    client: Arc<UnixStream>,
}

struct Patient<'a> {
    stream: &'a UnixStream,
    until: Instant,
}

impl Read for Patient<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        self.stream.read(buffer)
    }
}

impl Gate {
    pub fn open(folder: &Path, sites: &[String], outside: &Arc<dyn Outside>) -> io::Result<Self> {
        Near::read()?;
        let folder = File::open(folder)?;
        let place = PathBuf::from(format!("/proc/self/fd/{}/{NAME}", folder.as_raw_fd()));
        let listener = UnixListener::bind(&place)?;
        let shared = Arc::new(Shared {
            sites: sites.to_vec(),
            outside: outside.clone(),
            state: Mutex::default(),
            changed: Condvar::new(),
        });
        let own = shared.clone();
        thread::Builder::new().stack_size(STACK).spawn(move || attend(&own, &listener))?;
        Ok(Self { shared, place, _folder: folder })
    }

    pub fn close(&self) -> Refused {
        let mut state = self.shared.lock();
        let was_closed = std::mem::replace(&mut state.is_closed, true);
        for line in &state.lines {
            let _ = line.client.shutdown(Shutdown::Both);
            let _ = line.server.as_ref().map(|server| server.shutdown(Shutdown::Both));
        }
        let refused = std::mem::take(&mut state.refused);
        drop(state);
        self.shared.changed.notify_all();
        if !was_closed {
            let _ = UnixStream::connect(&self.place);
        }
        refused
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.close();
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.shared.lock().lines.retain(|line| line.number != self.number);
        self.shared.changed.notify_all();
    }
}

fn attend(shared: &Arc<Shared>, listener: &UnixListener) {
    loop {
        let found = listener.accept();
        let is_full = |state: &mut State| !state.is_closed && state.lines.len() >= AT_ONCE;
        let state = shared.changed.wait_while(shared.lock(), is_full);
        let mut state = state.unwrap_or_else(PoisonError::into_inner);
        if state.is_closed {
            return;
        }
        let Ok((client, _)) = found else {
            drop(state);
            thread::sleep(PAUSE);
            continue;
        };
        state.last += 1;
        let (number, client) = (state.last, Arc::new(client));
        state.lines.push(Line { number, client: client.clone(), server: None });
        drop(state);
        let turn = Turn { shared: shared.clone(), number, client };
        let _ = thread::Builder::new().stack_size(STACK).spawn(move || turn.serve());
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Turn {
    fn note(&self, name: &str, why: Why) {
        let mut state = self.shared.lock();
        if !state.is_closed {
            state.refused.add(name, why);
        }
    }

    fn answer(&self, code: u16, text: &str) -> io::Result<()> {
        let head = format!(
            "HTTP/1.1 {code} Stardome: {text}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        (&*self.client).write_all(head.as_bytes())
    }

    fn refuse(&self, name: &str, why: Why) -> io::Result<()> {
        self.note(name, why);
        let text = match why {
            Why::NotListed => "not in the list of the module",
            Why::Nearby => "it leads to this computer or to a local network",
            Why::NotSecure => "only HTTPS, on port 443",
            Why::OtherName | Why::HiddenName | Why::Odd => "not understood",
        };
        self.answer(403, text)
    }

    fn serve(&self) -> io::Result<()> {
        let mut reader =
            BufReader::new(Patient { stream: &self.client, until: Instant::now() + PATIENCE });
        let Some(first) = head(&mut reader)? else { return self.refuse("", Why::Odd) };
        let is_listed = |name: &String| self.shared.sites.contains(name);
        let name = match asked(&String::from_utf8_lossy(&first)) {
            Asked::Tunnel(name, PORT) if is_listed(&name) => name,
            Asked::Tunnel(name, port) if is_listed(&name) => {
                return self.refuse(&format!("{name}:{port}"), Why::NotSecure);
            }
            Asked::Plain(name) if is_listed(&name) => return self.refuse(&name, Why::NotSecure),
            Asked::Tunnel(name, _) | Asked::Plain(name) => {
                return self.refuse(&name, Why::NotListed);
            }
            Asked::Odd => return self.refuse("", Why::Odd),
        };
        let Some(addresses) = self.addresses(&name) else {
            return self.refuse(&name, Why::Nearby);
        };
        let mut found = addresses.into_iter().take(MOST_ADDRESSES);
        let connect = |address| {
            self.shared.outside.connect(SocketAddrV4::new(address, PORT), PATIENCE / 2).ok()
        };
        let Some(server) = found.find_map(connect).map(Arc::new) else {
            return self.answer(502, "the site cannot be reached");
        };
        if !self.keep(&server) {
            return Ok(());
        }
        (&*self.client).write_all(OPEN)?;
        reader.get_mut().until = Instant::now() + PATIENCE;
        let (start, found) = hello(&mut reader)?;
        match found {
            Hello::Named(other) if other == name => {}
            Hello::Named(other) => {
                self.note(&other, Why::OtherName);
                return (&*self.client).write_all(&WRONG_NAME);
            }
            Hello::Unnamed => {
                self.note(&name, Why::HiddenName);
                return (&*self.client).write_all(&WRONG_NAME);
            }
            Hello::NotSecure => {
                self.note(&name, Why::NotSecure);
                return Ok(());
            }
        }
        (&*server).write_all(&start)?;
        (&*server).write_all(reader.buffer())?;
        self.client.set_read_timeout(None)?;
        join(&self.client, &server)
    }

    fn addresses(&self, name: &str) -> Option<Vec<Ipv4Addr>> {
        let found = self.shared.outside.addresses(name).unwrap_or_default().into_iter();
        let mut found: Vec<_> = found
            .filter_map(|address| match address {
                IpAddr::V4(address) => Some(address),
                IpAddr::V6(_) => None,
            })
            .collect();
        found.dedup();
        let near = Near::read().ok()?;
        found.iter().all(|address| near.is_far(*address)).then_some(found)
    }

    fn keep(&self, server: &Arc<TcpStream>) -> bool {
        let mut state = self.shared.lock();
        let is_open = !state.is_closed;
        if let Some(line) = state.lines.iter_mut().find(|line| line.number == self.number) {
            line.server = Some(server.clone());
        }
        is_open
    }
}

fn head(reader: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut reader = reader.take(LARGEST_HEAD);
    let mut first = Vec::new();
    reader.read_until(b'\n', &mut first)?;
    let mut line = first.clone();
    while !matches!(&line[..], b"\r\n" | b"\n") {
        if !line.ends_with(b"\n") {
            return match reader.limit() {
                0 => Ok(None),
                _ => Err(io::ErrorKind::UnexpectedEof.into()),
            };
        }
        line.clear();
        reader.read_until(b'\n', &mut line)?;
    }
    Ok(Some(first))
}

pub fn join(near: &UnixStream, far: &TcpStream) -> io::Result<()> {
    let end = || {
        let _ = near.shutdown(Shutdown::Both);
        let _ = far.shutdown(Shutdown::Both);
    };
    thread::scope(|scope| {
        let back = thread::Builder::new().stack_size(STACK).spawn_scoped(scope, || {
            let _ = io::copy(&mut &*far, &mut &*near);
            end();
        });
        if back.is_ok() {
            let _ = io::copy(&mut &*near, &mut &*far);
        }
        end();
        back.map(drop)
    })
}
