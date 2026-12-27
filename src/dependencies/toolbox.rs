use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{env, process};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::kinds::ECOSYSTEMS;
use crate::programs;
use crate::scope::hex;

pub const VERSION: &str = "2.8.1";
pub const SCANNER_HOST: &str = "github.com/google/osv-scanner";
pub const DATA_HOST: &str = "osv-vulnerabilities.storage.googleapis.com";
pub const HOSTS: [&str; 2] = [SCANNER_HOST, DATA_HOST];
const NAME: &str = "osv-scanner";
const ANSWER: Duration = Duration::from_secs(60);
const DOWNLOAD: Duration = Duration::from_secs(3600);
const ABANDONED: Duration = Duration::from_secs(600);
const LARGEST: u64 = 2 << 30;
const HEADERS: usize = 64 << 10;
const DAY: u64 = 86400;

#[derive(Clone, Copy)]
pub struct Release {
    pub file: &'static str,
    pub size: u64,
    pub sum: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Missing {
    NoBuild,
    NoFolder,
    Absent,
    Altered,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    Missing(Missing),
    NoCurl,
    Download(String, Option<i32>),
    Unexpected(String),
    Write(String),
    Stopped,
}

pub struct Toolbox {
    pub release: Option<Release>,
    pub folder: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Data {
    pub size: u64,
    pub sum: String,
    pub tag: String,
    pub checked: u64,
}

pub struct Offer {
    pub ecosystem: &'static str,
    pub size: u64,
    pub is_current: bool,
    tag: String,
}

impl Toolbox {
    pub fn system() -> Self {
        Self { release: release(env::consts::OS, env::consts::ARCH), folder: data_folder() }
    }

    pub fn scanner(&self) -> Result<PathBuf, Missing> {
        let release = self.release.ok_or(Missing::NoBuild)?;
        let place = self.scanner_place()?;
        let Ok(found) = place.symlink_metadata() else { return Err(Missing::Absent) };
        let is_right = found.is_file()
            && found.len() == release.size
            && sum(&place).is_ok_and(|sum| sum == release.sum);
        if is_right { Ok(place) } else { Err(Missing::Altered) }
    }

    pub fn data_home(&self) -> Option<PathBuf> {
        self.folder.as_ref().map(|folder| folder.join("osv"))
    }

    pub fn data(&self, ecosystem: &str) -> Result<Data, Missing> {
        let data = self.record(ecosystem)?;
        let place = self.data_place(ecosystem)?;
        let is_right = place.metadata().is_ok_and(|found| found.len() == data.size)
            && sum(&place).is_ok_and(|sum| sum == data.sum);
        if is_right { Ok(data) } else { Err(Missing::Altered) }
    }

    pub fn record(&self, ecosystem: &str) -> Result<Data, Missing> {
        let place = self.data_place(ecosystem)?;
        if !place.is_file() {
            return Err(Missing::Absent);
        }
        let read = || {
            let text = fs::read(self.record_place(ecosystem).ok()?).ok()?;
            let record: Value = serde_json::from_slice(&text).ok()?;
            Some(Data {
                size: record["size"].as_u64()?,
                sum: record["sha256"].as_str()?.to_string(),
                tag: record["tag"].as_str()?.to_string(),
                checked: record["checked"].as_u64()?,
            })
        };
        read().ok_or(Missing::Altered)
    }

    pub fn is_set_up(&self) -> bool {
        ECOSYSTEMS.iter().any(|name| self.has(name))
    }

    pub fn has(&self, ecosystem: &str) -> bool {
        let places = [self.data_place(ecosystem), self.record_place(ecosystem)];
        places.into_iter().flatten().any(|place| place.is_file())
    }

    pub fn missing_size(&self, ecosystems: &[&str]) -> Option<u64> {
        let release = self.release.filter(|_| self.folder.is_some())?;
        let scanner = if self.scanner().is_ok() { 0 } else { release.size };
        Some(scanner + ecosystems.iter().map(|name| usual_size(name)).sum::<u64>())
    }

    pub fn remove(&self) -> Result<(), Trouble> {
        let folder = self.folder.as_ref().ok_or(Trouble::Missing(Missing::NoFolder))?;
        let data = folder.join("osv");
        if data.symlink_metadata().is_ok() {
            fs::remove_dir_all(data).map_err(unwritten)?;
        }
        for scanner in self.scanners() {
            fs::remove_file(scanner).map_err(unwritten)?;
        }
        let _ = fs::remove_dir(folder);
        Ok(())
    }

    pub fn size(&self) -> u64 {
        let data = ECOSYSTEMS.iter().filter_map(|name| self.data_place(name).ok());
        let sizes = data.chain(self.scanners()).filter_map(|place| place.metadata().ok());
        sizes.map(|found| found.len()).sum()
    }

    fn scanners(&self) -> Vec<PathBuf> {
        let entries = self.folder.iter().filter_map(|folder| fs::read_dir(folder).ok()).flatten();
        let places = entries.flatten().map(|entry| entry.path());
        let is_scanner = |place: &PathBuf| {
            let name = place.file_name().map(|name| name.to_string_lossy().into_owned());
            name.is_some_and(|name| name.starts_with(&format!("{NAME}-")))
        };
        places.filter(is_scanner).collect()
    }

    pub fn clear_leftovers(&self) {
        let data = ECOSYSTEMS.iter().filter_map(|name| self.data_place(name).ok());
        let data = data.filter_map(|place| fs::read_dir(place.parent()?).ok()).flatten().flatten();
        for place in data.map(|entry| entry.path()).chain(self.scanners()) {
            let touched = place.metadata().and_then(|data| data.modified()).ok();
            let age = touched.and_then(|time| time.elapsed().ok()).unwrap_or_default();
            if place.extension().is_some_and(|end| end == "part") && age > ABANDONED {
                let _ = fs::remove_file(place);
            }
        }
    }

    fn scanner_place(&self) -> Result<PathBuf, Missing> {
        let name = format!("{NAME}-{VERSION}{}", env::consts::EXE_SUFFIX);
        Ok(self.folder.as_ref().ok_or(Missing::NoFolder)?.join(name))
    }

    fn data_place(&self, ecosystem: &str) -> Result<PathBuf, Missing> {
        let home = self.data_home().ok_or(Missing::NoFolder)?;
        match ECOSYSTEMS.contains(&ecosystem) {
            true => Ok(home.join("osv-scalibr").join(ecosystem).join("all.zip")),
            false => Err(Missing::Absent),
        }
    }

    fn record_place(&self, ecosystem: &str) -> Result<PathBuf, Missing> {
        Ok(self.data_place(ecosystem)?.with_file_name("stardome.json"))
    }

    pub fn offer(&self, curl: &Path, ecosystem: &'static str) -> Result<Offer, Trouble> {
        let mut command = fetch(curl, &address(ecosystem));
        command.args(["--head", "--max-time", "60"]);
        let answer = programs::run(command, HEADERS, Instant::now() + ANSWER)
            .map_err(|_| Trouble::Download(ecosystem.to_string(), None))?;
        if answer.code != Some(0) {
            return Err(Trouble::Download(ecosystem.to_string(), answer.code));
        }
        let headers = String::from_utf8_lossy(&answer.out);
        let size = header(&headers, "content-length").and_then(|size| size.parse().ok());
        let size = size.filter(|size| *size > 0 && *size <= LARGEST);
        let size = size.ok_or_else(|| Trouble::Unexpected(ecosystem.to_string()))?;
        let tag = header(&headers, "etag").unwrap_or_default().to_string();
        let own = self.data(ecosystem).ok();
        let is_current = !tag.is_empty() && own.is_some_and(|own| own.tag == tag);
        Ok(Offer { ecosystem, size, is_current, tag })
    }

    pub fn take(&self, curl: &Path, offer: &Offer, watch: Watch) -> Result<Taken, Trouble> {
        let ecosystem = offer.ecosystem;
        let (draft, data) = match self.record(ecosystem) {
            Ok(data) if offer.is_current => (None, data),
            _ => {
                let place = self.data_place(ecosystem).map_err(Trouble::Missing)?;
                let address = address(ecosystem);
                let draft = download(curl, &address, &place, (ecosystem, offer.size), watch)?;
                let unexpected = || Trouble::Unexpected(ecosystem.to_string());
                if !is_archive(&draft.0).unwrap_or(false) {
                    return Err(unexpected());
                }
                let sum = sum(&draft.0).map_err(|_| unexpected())?;
                let data = Data { size: offer.size, sum, tag: offer.tag.clone(), checked: 0 };
                (Some(draft), data)
            }
        };
        Ok(Taken { ecosystem, draft, data: Data { checked: now(), ..data } })
    }

    pub fn keep(&self, Taken { ecosystem, draft, data }: Taken) -> Result<(), Trouble> {
        let place = self.data_place(ecosystem).map_err(Trouble::Missing)?;
        let record = self.record_place(ecosystem).map_err(Trouble::Missing)?;
        if let Some(draft) = draft {
            draft.keep(&place)?;
        }
        let text = json!({
            "size": data.size, "sha256": data.sum, "tag": data.tag, "checked": data.checked,
        });
        let draft = Draft::beside(&record)?;
        fs::write(&draft.0, format!("{text}\n")).map_err(unwritten)?;
        draft.keep(&record)
    }

    pub fn take_scanner(&self, curl: &Path, watch: Watch) -> Result<(), Trouble> {
        let release = self.release.ok_or(Trouble::Missing(Missing::NoBuild))?;
        let place = self.scanner_place().map_err(Trouble::Missing)?;
        let address =
            format!("https://{SCANNER_HOST}/releases/download/v{VERSION}/{}", release.file);
        let draft = download(curl, &address, &place, (NAME, release.size), watch)?;
        if sum(&draft.0).map_or(true, |sum| sum != release.sum) {
            return Err(Trouble::Unexpected(NAME.to_string()));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::Permissions::from_mode(0o700);
            fs::set_permissions(&draft.0, mode).map_err(unwritten)?;
        }
        draft.keep(&place)?;
        let is_old = |other: &PathBuf| {
            *other != place && !other.extension().is_some_and(|end| end == "part")
        };
        for old in self.scanners().into_iter().filter(is_old) {
            let _ = fs::remove_file(old);
        }
        Ok(())
    }
}

impl Trouble {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Missing(_) | Self::NoCurl => "system",
            Self::Download(_, Some(23)) | Self::Write(_) => "disk",
            Self::Download(..) => "connection",
            Self::Unexpected(_) => "changed",
            Self::Stopped => "stopped",
        }
    }
}

impl Data {
    pub fn days(&self) -> u64 {
        now().saturating_sub(self.checked) / DAY
    }

    pub fn day(&self) -> u64 {
        self.checked / DAY
    }
}

pub struct Draft(PathBuf);

pub struct Taken {
    ecosystem: &'static str,
    draft: Option<Draft>,
    data: Data,
}

pub type Watch<'a> = &'a mut dyn FnMut(u64) -> bool;

impl Draft {
    fn beside(place: &Path) -> Result<Self, Trouble> {
        let folder = place.parent().unwrap_or(place);
        fs::create_dir_all(folder).map_err(unwritten)?;
        let name = place.file_name().unwrap_or_default().to_string_lossy();
        let draft = Self(folder.join(format!("{name}.{}.part", process::id())));
        let _ = fs::remove_file(&draft.0);
        Ok(draft)
    }

    fn keep(self, place: &Path) -> Result<(), Trouble> {
        fs::rename(&self.0, place).map_err(unwritten)
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn unwritten(error: io::Error) -> Trouble {
    Trouble::Write(error.to_string())
}

fn fetch(curl: &Path, address: &str) -> Command {
    let mut command = Command::new(curl);
    command.args(["-q", "--fail", "--silent", "--location", "--proto", "=https"]);
    command.args(["--proto-redir", "=https", "--tlsv1.2", "--max-redirs", "5"]);
    command.args(["--connect-timeout", "20", "--speed-limit", "1000", "--speed-time", "60"]);
    command.arg(address).current_dir(env::temp_dir());
    command
}

fn download(
    curl: &Path,
    address: &str,
    place: &Path,
    (what, size): (&str, u64),
    watch: Watch,
) -> Result<Draft, Trouble> {
    let draft = Draft::beside(place)?;
    let mut command = fetch(curl, address);
    command.arg("--max-filesize").arg(size.to_string()).arg("--output").arg(&draft.0);
    let goes_on = || watch(draft.0.metadata().map_or(0, |found| found.len()));
    let code = match programs::watch(command, Instant::now() + DOWNLOAD, goes_on) {
        Ok(code) => code,
        Err(programs::Fault::Stopped) => return Err(Trouble::Stopped),
        Err(_) => None,
    };
    if code != Some(0) {
        return Err(Trouble::Download(what.to_string(), code));
    }
    match draft.0.metadata() {
        Ok(found) if found.len() == size => Ok(draft),
        _ => Err(Trouble::Unexpected(what.to_string())),
    }
}

pub fn usual_size(ecosystem: &str) -> u64 {
    match ecosystem {
        "npm" => 225_000_000,
        "PyPI" => 39_000_000,
        "Go" => 13_000_000,
        "Packagist" => 12_000_000,
        "Maven" => 11_000_000,
        "RubyGems" => 5_500_000,
        "crates.io" => 4_200_000,
        "NuGet" => 2_900_000,
        "Hex" => 1_500_000,
        _ => 100_000,
    }
}

fn address(ecosystem: &str) -> String {
    format!("https://{DATA_HOST}/{ecosystem}/all.zip")
}

fn header<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
    let named = headers.lines().filter_map(|line| line.split_once(':'));
    let mut same = named.filter(|(key, _)| key.trim().eq_ignore_ascii_case(name));
    same.next_back().map(|(_, value)| value.trim())
}

fn is_archive(place: &Path) -> io::Result<bool> {
    let mut file = File::open(place)?;
    let mut start = [0; 4];
    file.read_exact(&mut start)?;
    let size = file.metadata()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(64 << 10)))?;
    let mut end = Vec::new();
    file.read_to_end(&mut end)?;
    Ok(start == *b"PK\x03\x04" && end.windows(4).any(|bytes| bytes == b"PK\x05\x06"))
}

pub fn sum(place: &Path) -> io::Result<String> {
    let mut file = File::open(place)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hex(&hasher.finalize())),
            read => hasher.update(&buffer[..read]),
        }
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}

pub fn data_folder() -> Option<PathBuf> {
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
    let (file, size, sum) = match (system, processor) {
        ("linux", "x86_64") => (
            "osv-scanner_linux_amd64",
            62_931_104,
            "57f5f728d1d2e5fe74c38e9e900d3ce707316b206360cfc3a798eb997d183b1f",
        ),
        ("linux", "aarch64") => (
            "osv-scanner_linux_arm64",
            58_654_880,
            "883a9bd165b837e92a745ec87d7a307d663420009f553d1a78415a399a7d63fc",
        ),
        ("macos", "x86_64") => (
            "osv-scanner_darwin_amd64",
            64_232_496,
            "a4c9f489224ef5e0696fb7bb4d85bacdf24b668107af0c072f91298d68662c45",
        ),
        ("macos", "aarch64") => (
            "osv-scanner_darwin_arm64",
            60_378_802,
            "93c32a5854767fe0d99a5065ee082d9d9f62a20499b3dae2d0d7d21e62d84fe5",
        ),
        ("windows", "x86_64") => (
            "osv-scanner_windows_amd64.exe",
            64_193_024,
            "aa70d283726977941ff7a0f227601f763b359b68d81f24e8514e7fe7b90809af",
        ),
        ("windows", "aarch64") => (
            "osv-scanner_windows_arm64.exe",
            59_163_136,
            "b69ad6146847a06e01047dd1f67512745fd725289b67394235608943f6a087d9",
        ),
        _ => return None,
    };
    Some(Release { file, size, sum })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_answer_of_the_server_counts() {
        let headers = "HTTP/2 302\r\nContent-Length: 0\r\n\r\nHTTP/2 200\r\ncontent-length: 25\r\n\
            ETag: \"a:b\"\r\n\r\n";
        assert_eq!(header(headers, "content-length"), Some("25"));
        assert_eq!(header(headers, "etag"), Some("\"a:b\""));
        assert_eq!(header(headers, "date"), None);
    }

    #[test]
    fn only_a_whole_archive_is_accepted() {
        let folder = tempfile::TempDir::new().unwrap();
        let place = folder.path().join("a");
        for (bytes, whole) in [
            (&b"PK\x03\x04 and PK\x05\x06 the end"[..], true),
            (b"PK\x03\x04 cut", false),
            (b"<html>PK\x05\x06", false),
        ] {
            fs::write(&place, bytes).unwrap();
            assert_eq!(is_archive(&place).unwrap(), whole);
        }
    }

    #[test]
    fn data_that_changed_is_not_used() {
        let home = tempfile::TempDir::new().unwrap();
        let toolbox = Toolbox { release: None, folder: Some(home.path().to_path_buf()) };
        assert_eq!(toolbox.data("npm"), Err(Missing::Absent));
        assert_eq!(toolbox.data("../npm"), Err(Missing::Absent));
        let place = toolbox.data_place("npm").unwrap();
        fs::create_dir_all(place.parent().unwrap()).unwrap();
        fs::write(&place, "data").unwrap();
        assert_eq!(toolbox.data("npm"), Err(Missing::Altered));
        let record =
            json!({"size": 4, "sha256": sum(&place).unwrap(), "tag": "", "checked": now()});
        fs::write(toolbox.record_place("npm").unwrap(), record.to_string()).unwrap();
        assert_eq!(toolbox.data("npm").unwrap().days(), 0);
        fs::write(&place, "date").unwrap();
        assert_eq!(toolbox.data("npm"), Err(Missing::Altered));
        assert_eq!(toolbox.scanner(), Err(Missing::NoBuild));
    }
}
