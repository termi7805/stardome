use std::env;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::programs::{self, Fault};
use crate::scope::hex;

pub const VERSION: &str = "2.0.3";
const HOME: &str = "https://github.com/betterleaks/betterleaks/releases/download";
const NAME: &str = "betterleaks";
const ANSWER: Duration = Duration::from_secs(20);
const DOWNLOAD: Duration = Duration::from_secs(300);

#[derive(Clone, Copy)]
pub struct Release {
    pub archive: &'static str,
    pub size: usize,
    pub sum: &'static str,
    pub program_size: usize,
    pub program_sum: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Missing {
    Absent,
    Altered,
    OtherVersion(String),
    Broken,
    NoBuild,
    NoFolder,
    NoProgram(&'static str),
    Download(Option<i32>),
    WrongSum,
    Unpack,
    Write(String),
}

pub struct Toolbox {
    pub release: Option<Release>,
    pub folder: Option<PathBuf>,
    pub path: OsString,
    pub root: PathBuf,
}

impl Toolbox {
    pub fn system(root: &Path) -> Self {
        Self {
            release: release(env::consts::OS, env::consts::ARCH),
            folder: data_folder(),
            path: env::var_os("PATH").unwrap_or_default(),
            root: root.to_path_buf(),
        }
    }

    pub fn find(&self) -> Result<PathBuf, Missing> {
        let own = self.place();
        let mut missing = if self.release.is_some() { Missing::Absent } else { Missing::NoBuild };
        if let Some((release, own)) = self.release.zip(own).filter(|(_, own)| own.exists()) {
            if is_authentic(&own, &release) {
                return Ok(own);
            }
            missing = Missing::Altered;
        }
        let Some(installed) = self.program(NAME) else { return Err(missing) };
        let mut command = quiet(&installed);
        command.arg("--version");
        let answer = programs::run(command, |_| Ok(()), 1 << 10, Instant::now() + ANSWER)
            .ok()
            .filter(|answer| answer.code == Some(0))
            .ok_or(Missing::Broken)?;
        let version =
            String::from_utf8_lossy(&answer.out).trim().trim_start_matches('v').to_string();
        if version == VERSION { Ok(installed) } else { Err(Missing::OtherVersion(version)) }
    }

    pub fn download(&self) -> Result<PathBuf, Missing> {
        let release = self.release.ok_or(Missing::NoBuild)?;
        let place = self.place().ok_or(Missing::NoFolder)?;
        let curl = self.program("curl").ok_or(Missing::NoProgram("curl"))?;
        let tar = self.program("tar").ok_or(Missing::NoProgram("tar"))?;
        let archive = fetch(&curl, &release)?;
        if !is(&archive, release.sum) {
            return Err(Missing::WrongSum);
        }
        let mut command = Command::new(tar);
        command.args(["-xzOf", "-"]).arg(format!("{NAME}{}", env::consts::EXE_SUFFIX));
        command.current_dir(env::temp_dir());
        let feed = move |input: &mut BufWriter<_>| input.write_all(&archive);
        let deadline = Instant::now() + ANSWER;
        let program = programs::run(command, feed, release.program_size, deadline)
            .ok()
            .filter(|answer| is(&answer.out, release.program_sum))
            .ok_or(Missing::Unpack)?;
        write(&place, &program.out).map_err(|error| Missing::Write(error.to_string()))?;
        Ok(place)
    }

    fn place(&self) -> Option<PathBuf> {
        let name = format!("{NAME}-{VERSION}{}", env::consts::EXE_SUFFIX);
        Some(self.folder.as_ref()?.join(name))
    }

    fn program(&self, name: &str) -> Option<PathBuf> {
        let system = env::var_os("SystemRoot").filter(|_| cfg!(windows) && name != NAME);
        let system = system.map(|system| PathBuf::from(system).join("System32"));
        let folders = system.into_iter().chain(env::split_paths(&self.path));
        programs::find_in(folders, name, &self.root)
    }
}

pub fn quiet(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.env_clear();
    command.envs(
        ["SystemRoot", "SystemDrive"].iter().filter_map(|name| {
            env::var_os(name).filter(|_| cfg!(windows)).map(|value| (name, value))
        }),
    );
    if let Some(folder) = program.parent() {
        command.current_dir(folder);
    }
    command
}

fn fetch(curl: &Path, release: &Release) -> Result<Vec<u8>, Missing> {
    let mut command = Command::new(curl);
    command.args(["-q", "--fail", "--silent", "--location", "--proto", "=https"]);
    command.args(["--proto-redir", "=https", "--tlsv1.2", "--max-redirs", "5"]);
    command.args(["--connect-timeout", "20", "--output", "-"]);
    command.arg(format!("{HOME}/v{VERSION}/{}", release.archive));
    command.current_dir(env::temp_dir());
    let answer = programs::run(command, |_| Ok(()), release.size, Instant::now() + DOWNLOAD);
    match answer {
        Ok(answer) if answer.code == Some(0) => Ok(answer.out),
        Ok(answer) => Err(Missing::Download(answer.code)),
        Err(Fault::Endless) => Err(Missing::WrongSum),
        Err(Fault::Slow | Fault::Start(_)) => Err(Missing::Download(None)),
    }
}

fn write(place: &Path, program: &[u8]) -> io::Result<()> {
    let folder = place.parent().unwrap_or(place);
    fs::create_dir_all(folder)?;
    let draft = folder.join(format!("{NAME}-{}.part", std::process::id()));
    let _ = fs::remove_file(&draft);
    let written = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&draft)?;
        file.write_all(program)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o700))?;
        }
        file.sync_all()?;
        drop(file);
        fs::rename(&draft, place)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&draft);
    }
    written
}

fn is_authentic(program: &Path, release: &Release) -> bool {
    let mut bytes = Vec::new();
    let most = release.program_size as u64 + 1;
    let regular = program.symlink_metadata().is_ok_and(|data| data.is_file());
    regular
        && File::open(program).is_ok_and(|file| file.take(most).read_to_end(&mut bytes).is_ok())
        && is(&bytes, release.program_sum)
}

fn is(bytes: &[u8], sum: &str) -> bool {
    hex(&Sha256::digest(bytes)) == sum
}

fn data_folder() -> Option<PathBuf> {
    let home = || env::home_dir().filter(|home| home.is_absolute());
    let set = |name| env::var_os(name).map(PathBuf::from).filter(|folder| folder.is_absolute());
    let data = if cfg!(windows) {
        set("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        home().map(|home| home.join("Library/Application Support"))
    } else {
        set("XDG_DATA_HOME").or_else(|| home().map(|home| home.join(".local/share")))
    };
    data.map(|data| data.join("stardome"))
}

fn release(system: &str, processor: &str) -> Option<Release> {
    let (archive, size, sum, program_size, program_sum) = match (system, processor) {
        ("linux", "x86_64") => (
            "betterleaks_2.0.3_linux_x64.tar.gz",
            11_853_590,
            "08300905d9c526a19712779ba05084a734ed9fdcc633da72a8ec4a708a6ba2ac",
            28_397_728,
            "180e4c18aa5f556b4b8e25c900840370bced8b6775105de9b84b20ef7f96b171",
        ),
        ("linux", "aarch64") => (
            "betterleaks_2.0.3_linux_arm64.tar.gz",
            10_752_595,
            "8790663ed57553f56aa8b750773c745fc900a5bf88055a224317fea37f096927",
            26_280_096,
            "1f1b00e5a4088d0a931f84ed1e784d78299ad736fcecdf45ac83e201bf0db204",
        ),
        ("macos", "x86_64") => (
            "betterleaks_2.0.3_darwin_x64.tar.gz",
            12_030_661,
            "3a6dd8b2ccef0d6afedb5cffa32b5fcdafd19dda249f4df6a7366ab3f3c364a4",
            28_966_944,
            "44f29b65d05e2c246322cbe9aa7ee6397719f9e91a3d90155387f716f1a558a5",
        ),
        ("macos", "aarch64") => (
            "betterleaks_2.0.3_darwin_arm64.tar.gz",
            11_140_897,
            "66b4ee570aeb0a8183503c89f39c5f619a526756ddc07ceaf67e7903754b7fce",
            26_934_402,
            "1da6e503b2355f256c781cbaf74ddc9afb92413acf8c6123710b77b7af324474",
        ),
        ("windows", "x86_64") => (
            "betterleaks_2.0.3_windows_x64.zip",
            12_115_651,
            "16a54819cfa171e42f71ff2814ae88c4bd6d29761b53d2c62b0d0b50f059b2f6",
            29_123_584,
            "9eb36b93bae80b4b8da45aae107b036837a08e8f2cf2ca9cca517ebb82fdeaf1",
        ),
        ("windows", "aarch64") => (
            "betterleaks_2.0.3_windows_arm64.zip",
            10_880_975,
            "c53585ba82ebcf6e04a02e9e0fa79b9742038c8d64d0449659c2ab3559aa95be",
            26_605_568,
            "e4bcab82a972df1ec9cfebe3117ff4f3a64ede2dcb215574d7799dfbdc03c273",
        ),
        _ => return None,
    };
    Some(Release { archive, size, sum, program_size, program_sum })
}
