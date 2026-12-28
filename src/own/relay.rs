use std::ffi::OsString;
use std::io;
use std::net::{TcpListener, TcpStream};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use super::gate;
use super::sandbox::{GATE, RELAY, RELAY_WORD, RUN};

const PROXY: &str = "127.0.0.1:3128";
const VARIABLES: [&str; 4] = ["https_proxy", "HTTPS_PROXY", "http_proxy", "HTTP_PROXY"];
const START: &str = "start";
const SERVE: &str = "serve";
const STACK: usize = 128 << 10;
const PAUSE: Duration = Duration::from_millis(20);
const FAILED: u8 = 125;

pub fn relay(mut args: impl Iterator<Item = OsString>) -> Option<u8> {
    if args.next()? != RELAY_WORD {
        return None;
    }
    let step = args.next().unwrap_or_default();
    let done = match step.to_str() {
        Some(RUN) => run(args),
        Some(START) => step_with(SERVE).process_group(0).spawn().map(drop),
        Some(SERVE) => serve(),
        _ => Err(io::ErrorKind::InvalidInput.into()),
    };
    Some(match done {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("stardome: {error}");
            FAILED
        }
    })
}

fn step_with(step: &str) -> Command {
    let mut command = Command::new(RELAY);
    command.args([RELAY_WORD, step]);
    command
}

fn run(mut args: impl Iterator<Item = OsString>) -> io::Result<()> {
    let program = args.next().ok_or(io::ErrorKind::InvalidInput)?;
    let listener = TcpListener::bind(PROXY)?;
    let mut start = step_with(START);
    start.stdin(Stdio::from(std::os::fd::OwnedFd::from(listener)));
    let status = start.stdout(Stdio::null()).stderr(Stdio::null()).status()?;
    if !status.success() {
        return Err(io::Error::other("the module could not be given its network"));
    }
    let variables = VARIABLES.map(|name| (name, format!("http://{PROXY}")));
    Err(Command::new(program).args(args).envs(variables).exec())
}

fn serve() -> io::Result<()> {
    let listener = TcpListener::from(io::stdin().as_fd().try_clone_to_owned()?);
    loop {
        let started = listener.accept().and_then(|(client, _)| {
            thread::Builder::new().stack_size(STACK).spawn(move || pass(&client))
        });
        if started.is_err() {
            thread::sleep(PAUSE);
        }
    }
}

fn pass(client: &TcpStream) -> io::Result<()> {
    gate::join(&UnixStream::connect(GATE)?, client)
}
