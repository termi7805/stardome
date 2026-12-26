use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use std::{env, thread};

const PAUSE: Duration = Duration::from_millis(2);
const GLANCE: Duration = Duration::from_millis(100);
const BUSY: usize = 50;

#[derive(Debug)]
pub struct Answer {
    pub code: Option<i32>,
    pub out: Vec<u8>,
    pub err: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Fault {
    Start(String),
    Slow,
    Endless,
    Stopped,
}

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn find(name: &str, root: &Path) -> Option<PathBuf> {
    let name = format!("{name}{}", env::consts::EXE_SUFFIX);
    let root = root.canonicalize().ok()?;
    env::split_paths(&env::var_os("PATH")?)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(&name))
        .filter(|program| program.is_file())
        .find(|program| {
            let folder = program.parent().and_then(|folder| folder.canonicalize().ok());
            let real = program.canonicalize().ok();
            [folder, real].iter().flatten().all(|path| !path.starts_with(&root))
        })
}

pub fn run(mut command: Command, most: usize, deadline: Instant) -> Result<Answer, Fault> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = Running(start(&mut command).map_err(|error| Fault::Start(error.to_string()))?);
    let out = child.0.stdout.take().map(|pipe| read(pipe, most));
    let err = child.0.stderr.take().map(|pipe| read(pipe, most));
    let receive = |pipe: Option<Receiver<Vec<u8>>>| {
        let left = deadline.saturating_duration_since(Instant::now());
        let bytes = pipe.and_then(|pipe| pipe.recv_timeout(left).ok()).ok_or(Fault::Slow)?;
        if bytes.len() > most { Err(Fault::Endless) } else { Ok(bytes) }
    };
    let (out, err) = (receive(out)?, receive(err)?);
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.0.try_wait() {
            return Ok(Answer { code: status.code(), out, err });
        }
        thread::sleep(PAUSE);
    }
    Err(Fault::Slow)
}

pub fn watch(
    mut command: Command,
    deadline: Instant,
    mut goes_on: impl FnMut() -> bool,
) -> Result<Option<i32>, Fault> {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = Running(start(&mut command).map_err(|error| Fault::Start(error.to_string()))?);
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.0.try_wait() {
            return Ok(status.code());
        }
        if !goes_on() {
            return Err(Fault::Stopped);
        }
        thread::sleep(GLANCE);
    }
    Err(Fault::Slow)
}

fn read(pipe: impl Read + Send + 'static, most: usize) -> Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if pipe.take(most as u64 + 1).read_to_end(&mut bytes).is_ok() {
            let _ = sender.send(bytes);
        }
    });
    receiver
}

fn start(command: &mut Command) -> io::Result<Child> {
    for _ in 0..BUSY {
        match command.spawn() {
            Err(error) if error.kind() == ErrorKind::ExecutableFileBusy => thread::sleep(PAUSE),
            started => return started,
        }
    }
    command.spawn()
}
