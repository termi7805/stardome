use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;
use std::{env, fs};

use serde_json::Value;

use super::Way;
use super::exchange::{CHANGE, LARGEST_ANSWER, Request};
use super::gate::{self, Gate};
use super::sites::Refused;
use crate::config::own::Network;
use crate::content::RepoPath;
use crate::programs::{self, Fault};
use crate::temporary::Temporary;

pub const MEMORY: u64 = 1 << 30;
pub const TASKS: u32 = 256;
pub const SCRATCH: u64 = 256 << 20;
pub const HOME: &str = "/module";
pub const RELAY: &str = "/run/stardome/relay";
pub const RELAY_WORD: &str = "module-relay";
pub const RUN: &str = "run";
pub const GATE: &str = "/run/stardome/gate";
const FOLDERS: [&str; 3] = ["/usr/bin", "/bin", "/usr/local/bin"];
const LINKS: [&str; 6] = ["bin", "sbin", "lib", "lib32", "lib64", "libx32"];
const SHARED: [&str; 11] = [
    "alternatives",
    "ca-certificates",
    "crypto-policies",
    "fonts",
    "ld.so.cache",
    "ld.so.conf",
    "ld.so.conf.d",
    "localtime",
    "mime.types",
    "pki",
    "ssl",
];
const KILLED: i64 = 137;
const SCRIPT: &str = include_str!("run.sh");
const NESTED: &str = r#""$@"; exit $?"#;
const PASTA: [&str; 20] = [
    "--quiet",
    "--foreground",
    "--ipv4-only",
    "--config-net",
    "--ns-ifname=red0",
    "--address=192.0.2.1",
    "--netmask=29",
    "--gateway=192.0.2.2",
    "--dns-forward=192.0.2.3",
    "--no-map-gw",
    "--map-host-loopback=none",
    "--map-guest-addr=none",
    "--tcp-ports=none",
    "--udp-ports=none",
    "--tcp-ns=none",
    "--udp-ns=none",
    "--no-dhcp",
    "--no-dhcpv6",
    "--no-ndp",
    "--no-ra",
];
const RESOLVER: &str = "nameserver 192.0.2.3\n";
const PRIVATE: [&str; 7] = [
    "0.0.0.0/8",
    "10.0.0.0/8",
    "100.64.0.0/10",
    "169.254.0.0/16",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "224.0.0.0/3",
];

static STARTED: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lack {
    System,
    Program(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    Lack(Lack),
    Files(String),
    Start(String),
    Network(String),
    Limits,
    Slow,
    Endless,
    Stopped,
    Code(i64, String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub path: String,
    pub real: PathBuf,
    pub is_of_the_system: bool,
}

pub fn lack(network: bool) -> Option<Lack> {
    if !cfg!(target_os = "linux") || filter(env::consts::ARCH).is_none() {
        return Some(Lack::System);
    }
    let usual = ["/usr/bin/bwrap", "/usr/bin/systemd-run", "/bin/sh"];
    let more = ["/usr/bin/pasta", "/usr/bin/setpriv", "/usr/bin/unshare", "/usr/sbin/ip"];
    let needed = usual.into_iter().chain(more.into_iter().filter(|_| network));
    let mut missing = needed.filter(|path| !Path::new(path).is_file());
    missing.next().map(Lack::Program)
}

pub fn program(name: &str) -> Option<Program> {
    let places = match name.contains('/') {
        true => vec![name.to_string()],
        false => FOLDERS.iter().map(|folder| format!("{folder}/{name}")).collect(),
    };
    places.into_iter().find_map(|path| {
        let real = Path::new(&path).canonicalize().ok()?;
        let is_seen =
            real.starts_with("/usr") && (path.starts_with("/usr/") || path.starts_with("/bin/"));
        let is_plain = Path::new(&path).components().all(|part| part.as_os_str() != "..");
        (is_seen && is_plain && real.is_file()).then(|| Program {
            path,
            is_of_the_system: is_of_the_system(&real),
            real,
        })
    })
}

#[cfg(unix)]
fn is_of_the_system(real: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    real.ancestors().all(|place| {
        place.metadata().is_ok_and(|found| found.uid() == 0 && found.mode() & 0o022 == 0)
    })
}

#[cfg(not(unix))]
fn is_of_the_system(_: &Path) -> bool {
    false
}

#[cfg(unix)]
fn make_runnable(place: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(place, fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn make_runnable(_: &Path) -> std::io::Result<()> {
    Ok(())
}

pub struct Job<'a> {
    pub command: &'a [String],
    pub pieces: &'a [(RepoPath, Vec<u8>)],
    pub request: &'a Request<'a>,
    pub network: &'a Network,
    pub way: &'a Way,
    pub language: &'static str,
}

fn relay(job: &Job) -> Result<PathBuf, Trouble> {
    let program = job.way.program.clone().filter(|program| program.is_file());
    program.ok_or_else(|| Trouble::Network(String::new()))
}

pub fn run(job: &Job, deadline: Instant, refused: &mut Refused) -> Result<Vec<u8>, Trouble> {
    let is_open = *job.network == Network::Open;
    if let Some(lack) = lack(is_open) {
        return Err(Trouble::Lack(lack));
    }
    let failed = |error: std::io::Error| Trouble::Files(error.to_string());
    let filter = filter(env::consts::ARCH).ok_or(Trouble::Lack(Lack::System))?;
    let put = |folder: &str, path: &RepoPath| {
        RepoPath::new([folder.as_bytes(), b"/", path.as_bytes()].concat())
    };
    let own = |name: &str| RepoPath::new(format!("run/{name}"));
    let mut files: Vec<(RepoPath, &[u8])> = vec![
        (own("input"), job.request.text.as_bytes()),
        (own("filter"), &filter),
        (own("resolver"), RESOLVER.as_bytes()),
        (own("status"), b""),
    ];
    files.extend(job.pieces.iter().map(|(path, bytes)| (put("module", path), &bytes[..])));
    files.extend(job.request.files.iter().map(|(path, bytes)| (put("change", path), *bytes)));
    let written: Vec<_> = files.iter().map(|(path, bytes)| (path, *bytes)).collect();
    let folder = Temporary::write(&written).map_err(failed)?;
    let root = folder.folder();
    for name in ["module", "change"] {
        fs::create_dir_all(root.join(name)).map_err(failed)?;
    }
    for path in job.pieces.iter().filter_map(|(path, _)| path.inside()) {
        make_runnable(&root.join("module").join(path)).map_err(failed)?;
    }
    let place = |name: &str| root.join("run").join(name);
    let sites = job.network.sites();
    let relay = sites.map(|_| relay(job)).transpose()?;
    let unlimited = |error: std::io::Error| Trouble::Network(error.to_string());
    let gate = sites.map(|sites| Gate::open(&root.join("run"), sites, &job.way.outside));
    let gate = gate.transpose().map_err(unlimited)?;
    let mut options = Vec::new();
    for option in walls(root, job, relay.as_deref()) {
        options.extend_from_slice(option.as_encoded_bytes());
        options.push(0);
    }
    fs::write(place("options"), options).map_err(failed)?;
    let left = deadline.saturating_duration_since(Instant::now()).as_secs();
    let mut command = Command::new("/usr/bin/systemd-run");
    command.env_clear().current_dir("/");
    let session = ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"];
    command.envs(session.iter().filter_map(|name| Some((name, env::var_os(name)?))));
    let turn = STARTED.fetch_add(1, Ordering::Relaxed);
    command.args(["--user", "--scope", "--quiet", "--collect"]);
    command.arg(format!("--unit=stardome-{}-{turn}.scope", process::id()));
    for property in [
        format!("MemoryMax={MEMORY}"),
        "MemorySwapMax=0".to_string(),
        "OOMPolicy=continue".to_string(),
        format!("TasksMax={TASKS}"),
        "KillSignal=SIGKILL".to_string(),
        format!("RuntimeMaxSec={}", left + 5),
    ] {
        command.arg(format!("--property={property}"));
    }
    command.arg("--");
    let mut blocked = String::new();
    if is_open {
        command.args(["/usr/bin/setpriv", "--pdeathsig=KILL", "/usr/bin/unshare", "--user"]);
        command.args(["--map-current-user", "--pid", "--fork", "--kill-child=KILL"]);
        command.args(["--mount-proc", "--", "/bin/sh", "-c", NESTED, "sh", "/usr/bin/pasta"]);
        command.args(PASTA).arg("--");
        let table = fs::read_to_string("/proc/net/fib_trie").map_err(failed)?;
        blocked = PRIVATE
            .map(str::to_string)
            .into_iter()
            .chain(own_addresses(&table))
            .collect::<Vec<_>>()
            .join(" ");
    }
    command.args(["/bin/sh", "-c", SCRIPT, "sh"]);
    command.args(["options", "status", "filter", "input"].map(place));
    command.args([MEMORY.to_string(), TASKS.to_string(), "/usr/sbin/ip".to_string(), blocked]);
    command.args(relay.iter().flat_map(|_| [RELAY, RELAY_WORD, RUN]));
    command.args(job.command);
    let answer = programs::run(command, LARGEST_ANSWER, deadline);
    *refused = gate.map(|gate| gate.close()).unwrap_or_default();
    let answer = answer.map_err(|fault| match fault {
        Fault::Start(detail) => Trouble::Start(detail),
        Fault::Slow | Fault::Stopped => Trouble::Slow,
        Fault::Endless => Trouble::Endless,
    })?;
    let told = String::from_utf8_lossy(&answer.err);
    let last = told.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or_default();
    let status = fs::read_to_string(place("status")).map_err(failed)?;
    let events: Vec<Value> =
        status.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
    if events.iter().any(|event| event["limits"] == false) {
        return Err(Trouble::Limits);
    }
    match events.iter().find_map(|event| event["exit-code"].as_i64()) {
        Some(0) => Ok(answer.out),
        Some(KILLED) => Err(Trouble::Stopped),
        Some(code) => Err(Trouble::Code(code, last.to_string())),
        None if events.iter().any(|event| event["child-pid"].is_u64()) => Err(Trouble::Stopped),
        None => Err(Trouble::Start(last.to_string())),
    }
}

fn walls(root: &Path, job: &Job, relay: Option<&Path>) -> Vec<OsString> {
    let mut walls: Vec<OsString> = Vec::new();
    let mut add = |parts: &[&OsStr]| walls.extend(parts.iter().map(|part| part.to_os_string()));
    let words = |text: &'static str| text.split(' ').map(OsStr::new).collect::<Vec<_>>();
    add(&words("--unshare-user --disable-userns --uid 1000 --gid 1000 --unshare-pid"));
    add(&words("--unshare-ipc --unshare-uts --hostname stardome --unshare-cgroup"));
    add(&words("--die-with-parent --new-session --clearenv --ro-bind /usr /usr"));
    let is_open = *job.network == Network::Open;
    if !is_open {
        add(&words("--unshare-net"));
    }
    for name in LINKS {
        let path = Path::new("/").join(name);
        if let Ok(target) = path.read_link() {
            add(&["--symlink".as_ref(), target.as_os_str(), path.as_os_str()]);
        } else if path.is_dir() {
            add(&["--ro-bind".as_ref(), path.as_os_str(), path.as_os_str()]);
        }
    }
    for name in SHARED {
        let path = Path::new("/etc").join(name);
        add(&["--ro-bind-try".as_ref(), path.as_os_str(), path.as_os_str()]);
    }
    if is_open {
        let resolver = root.join("run/resolver");
        add(&["--ro-bind".as_ref(), resolver.as_os_str(), "/etc/resolv.conf".as_ref()]);
    }
    add(&words("--proc /proc --dev /dev"));
    add(&["--size".as_ref(), SCRATCH.to_string().as_ref(), "--tmpfs".as_ref(), "/tmp".as_ref()]);
    for (name, target) in [("module", HOME), ("change", CHANGE)] {
        add(&["--ro-bind".as_ref(), root.join(name).as_os_str(), target.as_ref()]);
    }
    if let Some(relay) = relay {
        let gate = root.join("run").join(gate::NAME);
        for (place, target) in [(relay, RELAY), (&gate, GATE)] {
            add(&["--ro-bind".as_ref(), place.as_os_str(), target.as_ref()]);
        }
    }
    for (name, value) in [
        ("PATH", &FOLDERS.join(":")[..]),
        ("HOME", "/tmp"),
        ("TMPDIR", "/tmp"),
        ("LANG", "C.UTF-8"),
        ("STARDOME_LANGUAGE", job.language),
    ] {
        add(&["--setenv".as_ref(), name.as_ref(), value.as_ref()]);
    }
    add(&["--chdir".as_ref(), HOME.as_ref(), "--remount-ro".as_ref(), "/".as_ref()]);
    walls
}

pub fn own_addresses(table: &str) -> Vec<String> {
    let (mut last, mut found) = ("", Vec::new());
    for line in table.lines() {
        if let Some(address) = line.trim_start().strip_prefix("|-- ") {
            last = address;
        } else if line.trim() == "/32 host LOCAL" {
            let is_private = last.parse().is_ok_and(|one: std::net::Ipv4Addr| {
                let [first, second, ..] = one.octets();
                one.is_private()
                    || one.is_loopback()
                    || one.is_link_local()
                    || one.is_unspecified()
                    || (first == 100 && second & 0xc0 == 64)
            });
            if !is_private && !found.iter().any(|known| known == last) {
                found.push(last.to_string());
            }
        }
    }
    found
}

fn filter(processor: &str) -> Option<Vec<u8>> {
    const LOAD: u16 = 0x20;
    const EQUAL: u16 = 0x15;
    const AT_LEAST: u16 = 0x35;
    const RETURN: u16 = 0x06;
    const ALLOW: u32 = 0x7fff_0000;
    const REFUSE: u32 = 0x0005_0001;
    let ring = [425, 426, 427];
    let (kind, others, old): (u32, [u32; 6], Option<u32>) = match processor {
        "x86_64" => (0xc000_003e, [248, 249, 250, 298, 321, 323], Some(0x4000_0000)),
        "aarch64" => (0xc000_00b7, [217, 218, 219, 241, 280, 282], None),
        _ => return None,
    };
    let mut checks: Vec<(u16, u32)> = old.map(|old| (AT_LEAST, old)).into_iter().collect();
    checks.extend(others.into_iter().chain(ring).map(|number| (EQUAL, number)));
    let count = checks.len() as u8;
    let mut steps = vec![(LOAD, 0, 0, 4), (EQUAL, 0, count + 2, kind), (LOAD, 0, 0, 0)];
    let numbered = checks.into_iter().zip(0..);
    steps.extend(numbered.map(|((code, value), at)| (code, count - at, 0, value)));
    steps.extend([(RETURN, 0, 0, ALLOW), (RETURN, 0, 0, REFUSE)]);
    let bytes = |(code, yes, no, value): (u16, u8, u8, u32)| {
        let ([a, b], [c, d, e, f]) = (code.to_ne_bytes(), value.to_ne_bytes());
        [a, b, yes, no, c, d, e, f]
    };
    Some(steps.into_iter().flat_map(bytes).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filter_jumps_to_its_last_step() {
        for processor in ["x86_64", "aarch64"] {
            let bytes = filter(processor).unwrap();
            let steps: Vec<_> = bytes.chunks(8).collect();
            let last = steps.len() - 1;
            assert_eq!(1 + 1 + usize::from(steps[1][3]), last);
            for (at, step) in steps.iter().enumerate().skip(3).take(steps.len() - 5) {
                assert_eq!(at + 1 + usize::from(step[2]), last, "{processor} {at}");
            }
        }
        assert_eq!(filter("riscv64"), None);
    }

    #[test]
    fn only_programs_of_the_system_are_seen() {
        for name in
            ["/etc/passwd", "../usr/bin/env", "/usr/bin/../bin/env", "./env", "no-such-program"]
        {
            assert_eq!(program(name), None, "{name}");
        }
    }
}
