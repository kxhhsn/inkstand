//! Versions of this program on GitHub, and getting files from there. The
//! firmware has versions of its own, see `firmware/published.rs`.

use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

use log::{debug, info};
use serde::Serialize;
use serde_json::Value;

use crate::http::{self, Http, HttpError};
use crate::util::{self, Fail, Res, service};

/// Where every version comes from. This is not a setting, because what is
/// installed from there may do everything on this computer.
pub const REPOSITORY: &str = "kxhhsn/inkstand";

/// Passes on files of GitHub where that is slow or cannot be reached. The
/// whole address of a file is put behind it.
pub const MIRROR: &str = "https://github.662002.xyz";

/// The checksums of all files of the newest version.
const SUMS: &str = "SHA256SUMS.txt";
const LARGEST: usize = 64 * 1024 * 1024;
/// So long a list of versions counts before it is asked for again.
pub const KEPT: Duration = Duration::from_secs(600);

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Release {
    pub version: String,
    pub preview: bool,
    /// Page with everything that belongs to this version.
    pub page: String,
    /// The program for this computer.
    pub package: Option<File>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct File {
    pub name: String,
    /// In bytes, 0 if it is not known yet.
    pub size: u64,
    pub url: String,
    #[serde(skip)]
    pub sha256: String,
}

/// How this program was installed, which decides how it is upgraded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Installed {
    Debian,
    Rpm,
    Windows,
    Mac,
    /// Somebody unpacked it.
    Archive,
}

impl Installed {
    pub fn here() -> Self {
        static HERE: LazyLock<Installed> = LazyLock::new(|| {
            let knows = |program: &str| {
                let answer = std::process::Command::new(program).args(["-q", "inkstand"]).output();
                answer.is_ok_and(|answer| answer.status.success())
            };
            match std::env::consts::OS {
                "windows" => Installed::Windows,
                "macos" => Installed::Mac,
                _ if Path::new("/var/lib/dpkg/info/inkstand.list").is_file() => Installed::Debian,
                _ if knows("rpm") => Installed::Rpm,
                _ => Installed::Archive,
            }
        });
        *HERE
    }

    /// Whether the new version can take the place of this one by itself.
    pub fn replaces_itself(self) -> bool {
        matches!(self, Self::Debian | Self::Rpm | Self::Windows)
    }

    /// How the name of the right package ends.
    fn ending(self) -> &'static str {
        let arm = cfg!(target_arch = "aarch64");
        match self {
            Self::Windows => "-windows-x86_64-setup.exe",
            Self::Mac => "-macos-arm64.dmg",
            Self::Debian if arm => "_arm64.deb",
            Self::Debian => "_amd64.deb",
            Self::Rpm if arm => ".aarch64.rpm",
            Self::Rpm => ".x86_64.rpm",
            Self::Archive if arm => "-linux-aarch64.tar.gz",
            Self::Archive => "-linux-x86_64.tar.gz",
        }
    }
}

/// The file of a version that is made for this computer.
fn package(mut files: impl Iterator<Item = File>) -> Option<File> {
    let ending = Installed::here().ending();
    files.find(|f| f.name.starts_with("inkstand") && f.name.ends_with(ending))
}

fn read(row: &Value) -> Option<Release> {
    if row["draft"] == true {
        return None;
    }
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    // The page of the firmware is in the same list.
    let version =
        row["tag_name"].as_str()?.strip_prefix('v').filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))?;
    let file = |asset: &Value| {
        let url = text(&asset["browser_download_url"]);
        let sha256 = text(&asset["digest"]).strip_prefix("sha256:").unwrap_or("").to_ascii_lowercase();
        (url.starts_with("https://github.com/") && sha256.len() == 64).then(|| File {
            name: text(&asset["name"]),
            size: asset["size"].as_u64().unwrap_or(0),
            url,
            sha256,
        })
    };
    Some(Release {
        version: version.to_string(),
        preview: row["prerelease"] == true,
        page: text(&row["html_url"]),
        package: package(row["assets"].as_array()?.iter().filter_map(file)),
    })
}

/// Published versions, newest first. The list and its checksums come from
/// GitHub itself. Only if that cannot be reached, the mirror is asked for the
/// newest version.
pub async fn list(http: &Http, mirror: &str) -> Res<Vec<Release>> {
    match ask_github(http, if mirror.is_empty() { 20 } else { 8 }).await {
        Err(problem) if !mirror.is_empty() => match newest(http, mirror).await {
            Some(release) => {
                info!("GitHub 无法访问，已从镜像读取最新版本。");
                Ok(vec![release])
            }
            None => Err(problem),
        },
        answer => answer,
    }
}

async fn ask_github(http: &Http, seconds: u64) -> Res<Vec<Release>> {
    let request = http
        .github()
        .get(format!("https://api.github.com/repos/{REPOSITORY}/releases?per_page=20"))
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(seconds));
    let (status, data) = http::json(request, 4 * 1024 * 1024).await.map_err(|e| {
        debug!("releases: {e:?}");
        Fail::Service("无法连接 GitHub，请检查网络或系统代理。".into())
    })?;
    match status {
        200 => {}
        403 | 429 => return service("GitHub 暂时限制了访问次数，请过一会儿再试。"),
        _ => return service(format!("GitHub 返回了错误（{status}），请稍后再试。")),
    }
    Ok(data.as_array().into_iter().flatten().filter_map(read).collect())
}

/// A mirror only passes on files. The one with the checksums names all others.
async fn newest(http: &Http, mirror: &str) -> Option<Release> {
    let address = format!("{mirror}/https://github.com/{REPOSITORY}/releases/latest/download/{SUMS}");
    let response = http.github().get(address).timeout(Duration::from_secs(20)).send().await.ok()?;
    if response.status() != 200 {
        return None;
    }
    let raw = http::body(response, 64 * 1024).await.ok()?;
    by_checksums(std::str::from_utf8(&raw).ok()?)
}

fn by_checksums(text: &str) -> Option<Release> {
    let rows: Vec<(&str, &str)> = text.lines().filter_map(|line| line.split_once("  ")).collect();
    // There is one installer for Windows, and it is named by the version.
    let version = rows.iter().find_map(|(_, name)| {
        let version = name.strip_prefix("inkstand-")?.strip_suffix("-windows-x86_64-setup.exe")?;
        version.bytes().all(|b| b.is_ascii_alphanumeric() || b"-+.".contains(&b)).then_some(version)
    })?;
    let file = |&(sha256, name): &(&str, &str)| {
        let known = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
        let plain = name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_+.".contains(&b));
        (known && plain).then(|| File {
            name: name.into(),
            size: 0,
            url: format!("https://github.com/{REPOSITORY}/releases/download/v{version}/{name}"),
            sha256: sha256.to_ascii_lowercase(),
        })
    };
    Some(Release {
        version: version.into(),
        preview: false,
        page: format!("https://github.com/{REPOSITORY}/releases/tag/v{version}"),
        package: package(rows.iter().filter_map(file)),
    })
}

/// A list that lies beside the files it names, with their checksums. It comes
/// from GitHub itself, and only if that cannot be reached from the mirror.
/// Null if nothing was published yet.
pub async fn index(http: &Http, mirror: &str, address: &str) -> Res<Value> {
    match ask(http, address, if mirror.is_empty() { 20 } else { 8 }).await {
        Err(problem) if !mirror.is_empty() => {
            let index = ask(http, &format!("{mirror}/{address}"), 20).await.map_err(|_| problem)?;
            info!("GitHub 无法访问，已改用镜像：{address}");
            Ok(index)
        }
        answer => answer,
    }
}

async fn ask(http: &Http, address: &str, seconds: u64) -> Res<Value> {
    let request = http.github().get(address).timeout(Duration::from_secs(seconds));
    let (status, data) = http::json(request, 4 * 1024 * 1024).await.map_err(|e| {
        debug!("{address}: {e:?}");
        Fail::Service("无法连接 GitHub，请检查网络或系统代理。".into())
    })?;
    match status {
        200 => Ok(data),
        404 => Ok(Value::Null),
        _ => service(format!("GitHub 返回了错误（{status}），请稍后再试。")),
    }
}

/// A file that such a list names. It lies in the same folder.
pub fn listed(row: &Value, folder: &str, ending: &str) -> Option<File> {
    let text = |name: &str| row[name].as_str().unwrap_or("").to_string();
    let (name, sha256) = (text("file"), text("sha256").to_ascii_lowercase());
    let plain = name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_+.".contains(&b));
    let checked = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
    let size = row["size"].as_u64().unwrap_or(0);
    (plain && checked && name.ends_with(ending)).then(|| File { url: format!("{folder}/{name}"), name, size, sha256 })
}

/// Download a file, reporting the share received, and check it. The mirror
/// goes first; what it cannot give comes from GitHub.
pub async fn download(http: &Http, mirror: &str, file: &File, progress: impl Fn(f32)) -> Res<Vec<u8>> {
    let mut problem = None;
    if !mirror.is_empty() && file.url.starts_with("https://github.com/") {
        match fetch(http, &format!("{mirror}/{}", file.url), file, &progress).await {
            Ok(data) => return Ok(data),
            Err(e) => {
                info!("镜像没有提供 {}，改为直接从 GitHub 下载。", file.name);
                problem = Some(e);
            }
        }
    }
    fetch(http, &file.url, file, &progress).await.map_err(|e| problem.unwrap_or(e))
}

async fn fetch(http: &Http, address: &str, file: &File, progress: &impl Fn(f32)) -> Res<Vec<u8>> {
    const PATIENCE: Duration = Duration::from_secs(30);
    let broken = || Fail::Service("下载中断，请检查网络、镜像地址或系统代理后重试。".into());
    let sent = tokio::time::timeout(PATIENCE, http.github().get(address).send()).await;
    let mut response = sent.map_err(|_| broken())?.map_err(|_| broken())?;
    if response.status() != 200 {
        return Err(broken());
    }
    let size = if file.size > 0 { file.size } else { response.content_length().unwrap_or(0) };
    if size as usize > LARGEST {
        return service("文件太大，没有下载。");
    }
    let mut data = Vec::with_capacity(size as usize);
    loop {
        // A stalled download is an error, a slow one is not.
        let chunk = tokio::time::timeout(PATIENCE, response.chunk()).await.map_err(|_| broken())?;
        let Some(chunk) = chunk.map_err(|_| broken())? else { break };
        data.extend_from_slice(&chunk);
        if data.len() > LARGEST {
            return service("文件太大，没有下载。");
        }
        progress(data.len() as f32 / size.max(1) as f32);
    }
    if util::sha256_hex(&data) != file.sha256 {
        return service("下载的文件和 GitHub 上登记的校验值不一致，没有使用。请重试。");
    }
    Ok(data)
}

impl From<HttpError> for Fail {
    fn from(_: HttpError) -> Self {
        Fail::Service("网络请求失败。".into())
    }
}

/// What versions are compared by.
pub fn number(version: &str) -> Vec<u64> {
    version.split(['-', '+']).next().unwrap_or("").split('.').map(|part| part.parse().unwrap_or(0)).collect()
}

/// Whether `candidate` is a later version than `current`.
pub fn newer(candidate: &str, current: &str) -> bool {
    number(candidate) > number(current)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn releases_are_read_with_their_checksums() {
        let name = format!("inkstand-1.2.0{}", Installed::here().ending());
        let row = json!({"tag_name": "v1.2.0", "draft": false, "prerelease": false,
            "html_url": "https://github.com/a/b/releases/tag/v1.2.0", "assets": [
            {"name": "SHA256SUMS.txt", "browser_download_url": "https://github.com/a/b/x"},
            {"name": "inkstand-1.2.0.other", "size": 6, "digest": format!("sha256:{}", "CD".repeat(32)),
             "browser_download_url": "https://github.com/a/b/releases/download/v1.2.0/inkstand-1.2.0.other"},
            {"name": name, "size": 5, "digest": format!("sha256:{}", "AB".repeat(32)),
             "browser_download_url": format!("https://github.com/a/b/releases/download/v1.2.0/{name}")}]});
        let release = read(&row).unwrap();
        assert_eq!((release.version.as_str(), release.preview), ("1.2.0", false));
        assert_eq!(release.page, "https://github.com/a/b/releases/tag/v1.2.0");
        let package = release.package.unwrap();
        assert_eq!((package.sha256, package.size), ("ab".repeat(32), 5));
        let mut other = row.clone();
        other["assets"][2]["browser_download_url"] = json!("https://evil.example/x");
        assert_eq!(read(&other).unwrap().package, None);
        other = row.clone();
        other["assets"][2]["digest"] = Value::Null;
        assert_eq!(read(&other).unwrap().package, None);
        other["draft"] = json!(true);
        assert_eq!(read(&other), None);
        // The firmware is no version of the program, however it is marked.
        for tag in ["papers3-firmware", "firmware-2.0", "version", "v", ""] {
            assert_eq!(read(&json!({"tag_name": tag, "prerelease": false, "assets": []})), None, "{tag}");
        }
    }

    #[test]
    fn the_checksums_name_the_newest_version() {
        let sum = "ab".repeat(32);
        let text = format!(
            "{sum}  firmware-licenses.txt\n{sum}  install-server.sh\n{sum}  inkstand-1.6.0-1.aarch64.rpm\n\
             {sum}  inkstand-1.6.0-1.x86_64.rpm\n{sum}  inkstand-1.6.0-linux-aarch64.tar.gz\n\
             {sum}  inkstand-1.6.0-linux-x86_64.tar.gz\n{sum}  inkstand-1.6.0-macos-arm64.dmg\n\
             {sum}  inkstand-1.6.0-windows-x86_64-setup.exe\n\
             {sum}  inkstand-docker-1.6.0-aarch64.tar.gz\n{sum}  inkstand-docker-1.6.0-x86_64.tar.gz\n\
             {sum}  inkstand-server-1.6.0-aarch64.tar.gz\n{sum}  inkstand-server-1.6.0-x86_64.tar.gz\n\
             {sum}  inkstand_1.6.0_amd64.deb\n{sum}  inkstand_1.6.0_arm64.deb\n{sum}  ../../evil.bin\n"
        );
        let release = by_checksums(&text).unwrap();
        assert_eq!((release.version.as_str(), release.preview), ("1.6.0", false));
        let folder = "https://github.com/kxhhsn/inkstand/releases/download/v1.6.0";
        let package = release.package.unwrap();
        assert!(package.name.contains("1.6.0") && package.url.starts_with(folder), "{package:?}");
        assert_eq!((package.sha256.as_str(), package.size), (sum.as_str(), 0));
        assert_eq!(by_checksums("<!DOCTYPE html>"), None);
        // Every way to install the program has a package of its own, and none gets that of a server or for Docker.
        let names: Vec<&str> = text.lines().filter_map(|line| line.split_whitespace().nth(1)).collect();
        for way in [Installed::Debian, Installed::Rpm, Installed::Windows, Installed::Mac, Installed::Archive] {
            let fitting: Vec<&&str> = names.iter().filter(|name| name.ends_with(way.ending())).collect();
            let other = ["server", "docker"].iter().any(|word| fitting[0].contains(word));
            assert!(fitting.len() == 1 && !other, "{way:?} {fitting:?}");
        }
        assert_eq!(by_checksums(&format!("{sum}  inkstand-1/../x-windows-x86_64-setup.exe")), None);
    }

    #[test]
    fn versions_are_compared_by_number() {
        assert!(newer("1.10.0", "1.9.3") && newer("2.0.0", "1.9.9"));
        assert!(!newer("1.2.0", "1.2.0") && !newer("1.2.0-beta", "1.2.0") && !newer("0.9", "1.0"));
        // The firmware leaves the last part out.
        assert!(newer("2.0", "1.5.1") && newer("2.10", "2.9") && !newer("1.5.0", "2.0"));
    }
}
