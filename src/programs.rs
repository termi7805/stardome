use std::io::{self, BufWriter, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use std::{env, thread};

const PAUSE: Duration = Duration::from_millis(2);
const BUSY: usize = 50;

#[derive(Debug)]
pub struct Answer {
    pub code: Option<i32>,
    pub out: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Fault {
    Start(String),
    Slow,
    Endless,
}

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn find(name: &str, root: &Path) -> Option<PathBuf> {
    find_in(env::split_paths(&env::var_os("PATH")?), name, root)
}

pub fn find_in(folders: impl Iterator<Item = PathBuf>, name: &str, root: &Path) -> Option<PathBuf> {
    let name = format!("{name}{}", env::consts::EXE_SUFFIX);
    let root = root.canonicalize().ok()?;
    folders
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(&name))
        .filter(|program| program.is_file())
        .find(|program| {
            let folder = program.parent().and_then(|folder| folder.canonicalize().ok());
            let real = program.canonicalize().ok();
            [folder, real].iter().flatten().all(|path| !path.starts_with(&root))
        })
}

pub fn run(
    mut command: Command,
    feed: impl FnOnce(&mut BufWriter<ChildStdin>) -> io::Result<()> + Send + 'static,
    most: usize,
    deadline: Instant,
) -> Result<Answer, Fault> {
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = Running(start(&mut command).map_err(|error| Fault::Start(error.to_string()))?);
    if let Some(stdin) = child.0.stdin.take() {
        thread::spawn(move || {
            let mut stdin = BufWriter::new(stdin);
            feed(&mut stdin).and_then(|()| stdin.flush())
        });
    }
    let (sender, receiver) = mpsc::channel();
    if let Some(stdout) = child.0.stdout.take() {
        thread::spawn(move || {
            let mut out = Vec::new();
            if stdout.take(most as u64 + 1).read_to_end(&mut out).is_ok() {
                let _ = sender.send(out);
            }
        });
    }
    let left = deadline.saturating_duration_since(Instant::now());
    let out = receiver.recv_timeout(left).map_err(|_| Fault::Slow)?;
    if out.len() > most {
        return Err(Fault::Endless);
    }
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.0.try_wait() {
            return Ok(Answer { code: status.code(), out });
        }
        thread::sleep(PAUSE);
    }
    Err(Fault::Slow)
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
