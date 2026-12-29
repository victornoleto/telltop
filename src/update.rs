//! Newer versions of telltop: whether there is one, and how it takes the place of this one.

use crate::ai::block_on;
use crate::text::{Text, fill};
use reqwest::{Client, header::LOCATION, redirect::Policy};
use rustix::fs::{Access, access};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// The page with every version. What changed in the newest one is at the top.
pub const PAGE: &str = "https://github.com/victornoleto/telltop/releases";
/// The same script that people install telltop with. It checks what it downloads.
const INSTALLER: &str = include_str!("../install.sh");
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);

impl Version {
    pub fn this() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Self([0; 3]))
    }
    /// Three numbers and nothing else, because it becomes part of an address and goes to a script.
    pub fn parse(text: &str) -> Option<Self> {
        let number = |part: &str| part.bytes().all(|b| b.is_ascii_digit()).then(|| part.parse().ok())?;
        let mut numbers = text.split('.').map(number);
        let version = Self([numbers.next()??, numbers.next()??, numbers.next()??]);
        numbers.next().is_none().then_some(version)
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

/// Who can put a new version in the place of this one.
#[derive(Debug, Clone, PartialEq)]
pub enum Way {
    /// telltop itself, in this folder.
    Itself(PathBuf),
    /// Cargo, which keeps a list of what it installed.
    Cargo,
    /// A package of the system, or whoever may write there.
    Package,
}

impl Way {
    /// For the file that is running. Ask at the start, because the file has no name after it was replaced.
    pub fn here() -> Self {
        std::env::current_exe().map_or(Self::Package, |file| Self::of(&file))
    }
    fn of(file: &Path) -> Self {
        let Some(folder) = file.parent().filter(|_| file.ends_with("telltop")) else { return Self::Package };
        let list = folder.parent().and_then(|root| fs::read_to_string(root.join(".crates.toml")).ok());
        if list.is_some_and(|list| list.contains("\"telltop ")) {
            return Self::Cargo;
        }
        // The rest of /usr belongs to the packages, also when root may write there.
        let ours = !folder.starts_with("/usr") || folder.starts_with("/usr/local");
        if ours && access(folder, Access::WRITE_OK).is_ok() { Self::Itself(folder.into()) } else { Self::Package }
    }
    /// What the user has to do, when telltop cannot do it: a sentence, and the command or the page it is about.
    pub fn advice(&self, text: &Text) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Itself(_) => None,
            Self::Cargo => Some((text.run_yourself, "cargo install --locked telltop")),
            Self::Package => Some((text.from_package, PAGE)),
        }
    }
}

/// What there is to say about it.
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    Looking,
    /// This is the newest one.
    Newest,
    Out(Version),
    Installing(Version),
    Installed(Version),
    Failed(String),
}

impl News {
    pub fn words(&self, text: &Text) -> String {
        let this = Version::this().to_string();
        match self {
            Self::Looking => text.looking.into(),
            Self::Newest => fill(text.newest, &[&this]),
            Self::Out(version) => fill(text.version_out, &[&version.to_string(), &this]),
            Self::Installing(version) => fill(text.installing, &[&version.to_string()]),
            Self::Installed(version) => fill(text.installed, &[&version.to_string()]),
            Self::Failed(why) => fill(text.could_not_update, &[why.trim_end_matches('.')]),
        }
    }
}

/// The installer knows the same variable.
fn releases() -> String {
    std::env::var("TELLTOP_RELEASES").unwrap_or_else(|_| PAGE.into())
}

/// Asks GitHub which version is the newest. The request says nothing about this computer or who uses it.
pub fn newest(text: &Text) -> Result<Version, String> {
    newest_at(&releases(), text)
}

fn newest_at(releases: &str, text: &Text) -> Result<Version, String> {
    // The address that the page leads to is the answer, so nobody has to go there.
    let policy = Policy::custom(|to| {
        if to.url().path().contains("/tag/") || to.previous().len() > 5 { to.stop() } else { to.follow() }
    });
    let client = Client::builder().user_agent("telltop").referer(false).redirect(policy);
    let ask = async {
        // Fails on a system without certificates, and only the innermost error says so.
        let client = client.timeout(Duration::from_secs(10)).build().map_err(|e| innermost(&e))?;
        let answer = client.head(format!("{releases}/latest")).send().await;
        answer.map_err(|e| fill(if e.is_timeout() { text.too_slow } else { text.no_connection }, &["github.com"]))
    };
    let answer = block_on(ask)?;
    let to = answer.headers().get(LOCATION).and_then(|to| to.to_str().ok());
    to.and_then(|to| Version::parse(to.rsplit_once("/tag/v")?.1)).ok_or_else(|| text.unreadable.into())
}

fn innermost(error: &dyn std::error::Error) -> String {
    error.source().map_or_else(|| error.to_string(), innermost)
}

/// The newest version, if it is newer than this one, and whether that is news. Looks once a day, and `file` remembers
/// when it did and what it found.
pub fn once_a_day(file: &Path, look: impl FnOnce() -> Result<Version, String>) -> Option<(Version, bool)> {
    let looked = fs::metadata(file).and_then(|data| data.modified()).ok().and_then(|at| at.elapsed().ok());
    if looked.is_some_and(|ago| ago < EVERY) {
        return None;
    }
    let version = look().ok()?;
    let known = fs::read_to_string(file).is_ok_and(|known| known == version.to_string());
    // What cannot be remembered is not told either, or it would come back on every start.
    fs::create_dir_all(file.parent()?).ok()?;
    fs::write(file, version.to_string()).ok()?;
    (version > Version::this()).then_some((version, !known))
}

/// Puts a version in this folder. The file is replaced in one step, so the telltop that is open goes on.
pub fn install(version: Version, folder: &Path, text: &Text) -> News {
    install_from(&releases(), version, folder, text)
}

fn install_from(releases: &str, version: Version, folder: &Path, text: &Text) -> News {
    let done = Command::new("timeout")
        .args(["300", "sh", "-c", INSTALLER])
        .env("TELLTOP_RELEASES", releases)
        .env("TELLTOP_VERSION", format!("v{version}"))
        .env("TELLTOP_BIN", folder)
        .stdin(Stdio::null())
        .output();
    match done {
        Ok(done) if done.status.success() => News::Installed(version),
        Ok(done) if done.status.code() == Some(124) => News::Failed(fill(text.too_slow, &["github.com"])),
        Ok(done) => {
            let said = String::from_utf8_lossy(&done.stderr);
            let why = said.lines().last().unwrap_or_default();
            // The script speaks English only, so its usual reasons are said again in the language of the screen.
            News::Failed(match why.strip_prefix("telltop: ").unwrap_or(why) {
                why if why.starts_with("could not download") => text.not_downloaded.into(),
                why if why.starts_with("the download is damaged") => text.damaged.into(),
                why => why.into(),
            })
        }
        Err(error) => News::Failed(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt;
    use std::thread::{self, JoinHandle};
    use std::time::SystemTime;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }
    fn folder(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("telltop-update-{}-{test}", std::process::id()));
        _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_version_is_three_numbers_and_nothing_else() {
        assert_eq!(version("0.6.0").to_string(), "0.6.0");
        assert_eq!(Version::this().to_string(), env!("CARGO_PKG_VERSION"));
        for wrong in
            ["", "0.6", "0.6.0.1", "0.6.0-rc1", "0.6.0;reboot", "0.6.0\n", " 0.6.0", "+1.2.3", "v0.6.0", "0..6"]
        {
            assert_eq!(Version::parse(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn versions_compare_as_numbers() {
        for (old, new) in [("0.5.0", "0.6.0"), ("0.9.0", "0.10.0"), ("0.10.9", "1.0.0"), ("1.2.3", "1.2.4")] {
            assert!(version(old) < version(new), "{old} and {new}");
        }
    }

    /// Gives each request the next answer, and returns what was asked.
    fn server(answers: &'static [&'static str]) -> (String, JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/telltop/releases", listener.local_addr().unwrap());
        let handle = thread::spawn(move || {
            let mut seen = Vec::new();
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buffer = [0; 4096];
                loop {
                    let n = stream.read(&mut buffer).unwrap();
                    seen.extend_from_slice(&buffer[..n]);
                    if seen.ends_with(b"\r\n\r\n") {
                        break;
                    }
                }
                stream.write_all(answer.as_bytes()).unwrap();
            }
            String::from_utf8(seen).unwrap()
        });
        (url, handle)
    }

    #[test]
    fn github_says_which_version_is_the_newest() {
        let (url, seen) = server(&[
            "HTTP/1.1 302 Found\r\nlocation: https://github.com/victornoleto/telltop/releases/tag/v0.10.2\r\n\
             content-length: 0\r\nconnection: close\r\n\r\n",
        ]);
        assert_eq!(newest_at(&url, Text::of("en")), Ok(version("0.10.2")));
        let seen = seen.join().unwrap().to_lowercase();
        let mut lines = seen.lines().filter(|line| !line.is_empty());
        assert_eq!(lines.next(), Some("head /telltop/releases/latest http/1.1"));
        let names: Vec<&str> = lines.map(|line| line.split(':').next().unwrap()).collect();
        assert!(names.iter().all(|name| ["host", "accept", "accept-encoding", "user-agent"].contains(name)), "{seen}");
        assert!(seen.contains("user-agent: telltop\r\n"), "not even which version asks: {seen}");
    }

    #[test]
    fn it_follows_the_project_to_another_name() {
        let (url, seen) = server(&[
            "HTTP/1.1 301 Moved\r\nlocation: /other/releases/latest\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
            "HTTP/1.1 302 Found\r\nlocation: /other/releases/tag/v1.2.3\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
        ]);
        assert_eq!(newest_at(&url, Text::of("en")), Ok(version("1.2.3")));
        assert!(seen.join().unwrap().contains("HEAD /other/releases/latest"));
    }

    #[test]
    fn it_does_not_go_around_in_circles() {
        const BACK: &str = "HTTP/1.1 302 Found\r\nlocation: /telltop/releases/latest\r\ncontent-length: 0\r\n\
                            connection: close\r\n\r\n";
        let (url, seen) = server(&[BACK; 6]);
        assert_eq!(newest_at(&url, Text::of("en")), Err(Text::of("en").unreadable.into()));
        seen.join().unwrap();
    }

    #[test]
    fn an_answer_that_is_not_a_version_is_not_used() {
        let answers: [&'static [&'static str]; 4] = [
            &[
                "HTTP/1.1 302 Found\r\nlocation: https://example.org/tag/v9.9.9$(reboot)\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
            ],
            &[
                "HTTP/1.1 302 Found\r\nlocation: https://github.com/victornoleto/telltop/releases/tag/nightly\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
            ],
            &["HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"],
            &["HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"],
        ];
        for answer in answers {
            let (url, seen) = server(answer);
            assert_eq!(newest_at(&url, Text::of("en")), Err(Text::of("en").unreadable.into()), "{answer:?}");
            seen.join().unwrap();
        }
    }

    #[test]
    fn without_a_connection_it_says_so() {
        // Nobody listens there any more.
        let url = format!("http://{}", TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap());
        assert_eq!(newest_at(&url, Text::of("en")), Err("could not connect to github.com".into()));
    }

    #[test]
    fn it_looks_once_a_day_and_each_version_is_news_once() {
        let file = folder("day").join("deep/version");
        let yesterday = || {
            let at = SystemTime::now() - Duration::from_secs(25 * 60 * 60);
            fs::File::options().write(true).open(&file).unwrap().set_modified(at).unwrap();
        };
        let never = || panic!("too soon");
        let (one, two) = (version("900.0.0"), version("900.0.1"));
        assert_eq!(once_a_day(&file, || Ok(one)), Some((one, true)));
        assert_eq!(once_a_day(&file, never), None);
        yesterday();
        assert_eq!(once_a_day(&file, || Ok(one)), Some((one, false)), "the user knows");
        assert_eq!(once_a_day(&file, never), None);
        yesterday();
        assert_eq!(once_a_day(&file, || Ok(two)), Some((two, true)));
    }

    #[test]
    fn the_same_or_an_older_version_is_not_worth_a_word() {
        for (name, other) in [("same", Version::this()), ("older", version("0.0.1"))] {
            let file = folder(name).join("version");
            assert_eq!(once_a_day(&file, || Ok(other)), None);
            assert_eq!(once_a_day(&file, || panic!("too soon")), None, "but it did look");
        }
    }

    #[test]
    fn without_an_answer_it_looks_again_the_next_time() {
        let file = folder("offline").join("version");
        assert_eq!(once_a_day(&file, || Err("offline".into())), None);
        assert_eq!(once_a_day(&file, || Ok(version("900.0.0"))), Some((version("900.0.0"), true)));
    }

    #[test]
    fn it_does_not_ask_what_it_could_not_remember_asking() {
        let dir = folder("full");
        // A file where the folder should be: works as root too.
        fs::write(dir.join("cache"), "").unwrap();
        assert_eq!(once_a_day(&dir.join("cache/version"), || Ok(version("900.0.0"))), None);
    }

    #[test]
    fn a_file_belongs_to_whoever_installed_it() {
        let root = folder("way");
        let bin = root.join("bin");
        fs::create_dir(&bin).unwrap();
        let file = bin.join("telltop");
        fs::write(&file, "").unwrap();
        assert_eq!(Way::of(&file), Way::Itself(bin.clone()));
        assert_eq!(Way::of(&bin.join("tt")), Way::Package, "the installer would put another one beside it");

        fs::write(root.join(".crates.toml"), "[v1]\n\"ripgrep 15.1.0 (registry+x)\" = [\"rg\"]\n").unwrap();
        assert_eq!(Way::of(&file), Way::Itself(bin.clone()), "cargo put another program there");
        fs::write(root.join(".crates.toml"), "[v1]\n\"telltop 0.5.0 (registry+x)\" = [\"telltop\"]\n").unwrap();
        assert_eq!(Way::of(&file), Way::Cargo);

        // Also for root, who may write there.
        for path in ["/usr/bin/telltop", "/usr/sbin/telltop", "/nix/store/abc-telltop/bin/telltop"] {
            assert_eq!(Way::of(Path::new(path)), Way::Package, "{path}");
        }
        assert_eq!(Way::of(Path::new("")), Way::Package, "unknown");
    }

    /// A release in a folder, as `install.sh` expects it.
    fn release(root: &Path, version: Version, program: &str) -> String {
        let from = root.join(format!("releases/download/v{version}"));
        fs::create_dir_all(&from).unwrap();
        fs::write(from.join("telltop"), program).unwrap();
        fs::set_permissions(from.join("telltop"), fs::Permissions::from_mode(0o755)).unwrap();
        let file = format!("telltop-linux-{}.tar.gz", std::env::consts::ARCH);
        let make = format!("tar -czf {file} telltop && rm telltop && sha256sum {file} > SHA256SUMS");
        assert!(Command::new("sh").args(["-c", &make]).current_dir(&from).status().unwrap().success());
        format!("file://{}/releases", root.display())
    }

    #[test]
    fn a_new_version_takes_the_place_of_the_old_one() {
        let root = folder("install");
        let new = version("900.0.0");
        let releases = release(&root, new, "#!/bin/sh\necho telltop 900.0.0\n");
        let bin = root.join("bin with a space");
        fs::create_dir(&bin).unwrap();
        fs::write(bin.join("telltop"), "old").unwrap();
        let text = Text::of("en");
        assert_eq!(install_from(&releases, new, &bin, text), News::Installed(new));
        assert!(fs::read_to_string(bin.join("telltop")).unwrap().contains("900.0.0"));
        assert_eq!(fs::read_dir(&bin).unwrap().count(), 1, "nothing is left behind");
    }

    #[test]
    fn a_damaged_download_leaves_the_old_version_alone() {
        let root = folder("damaged");
        let new = version("900.0.0");
        let releases = release(&root, new, "#!/bin/sh\n");
        let sums = root.join("releases/download/v900.0.0/SHA256SUMS");
        let wrong = fs::read_to_string(&sums).unwrap().replace(|c: char| c.is_ascii_digit(), "0");
        fs::write(&sums, wrong).unwrap();
        let bin = root.join("bin");
        fs::create_dir(&bin).unwrap();
        fs::write(bin.join("telltop"), "old").unwrap();
        for text in Text::ALL {
            assert_eq!(install_from(&releases, new, &bin, text), News::Failed(text.damaged.into()));
            let gone = install_from(&releases, version("900.0.1"), &bin, text);
            assert_eq!(gone, News::Failed(text.not_downloaded.into()));
        }
        assert_eq!(fs::read_to_string(bin.join("telltop")).unwrap(), "old");
    }
}
