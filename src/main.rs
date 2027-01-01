//! Keep free-Apple-ID (7-day) sideloaded iPhone apps alive: whenever the phone is on USB or the
//! same Wi-Fi as this computer, re-sign every app and reinstall it. Linux, macOS, Windows.
//! No store app on the phone. See README.md.

mod install;
mod sign;

use std::{
    fs::OpenOptions,
    io::{BufRead, BufReader, Read, Write},
    net::IpAddr,
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    sync::OnceLock,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rootcause::prelude::*;
use tracing_subscriber::filter::LevelFilter;

/// The device side (find the phone, install apps) is pymobiledevice3, run by uv from this script.
const PHONE_PY: &str = include_str!("../scripts/phone.py");
const PYMOBILEDEVICE3: &str = "pymobiledevice3==11.82.0";
/// phone.py's exit code when the phone is neither on USB nor on this Wi-Fi.
const OUT_OF_REACH: i32 = 3;
// Renewing more often than this is pointless; the scheduler calls us every 30 minutes.
const MIN_AGE: Duration = Duration::from_secs(4 * 24 * 3600);
// Free signing lasts 7 days; warn a day before.
const WARN_AGE: Duration = Duration::from_secs(6 * 24 * 3600);

const USAGE: &str = "\
usage: ipa-renew [--install] [--force] [--login] [--host <ip>]

Re-signs every .ipa in the apps folder and reinstalls it on the paired iPhone, over USB or
the same Wi-Fi. Does nothing if the last renewal is under 4 days old, unless --force.

  --install      set everything up: copy this program into place, log in, renew, and run it
                 every 30 minutes from now on
  --force        renew now regardless of age
  --login        ask for your Apple ID and password (and 2FA code), save them, then renew now
  --host <ip>    reach the phone at this address instead of looking for it
  --version      print the version and exit

env: IPA_UDID (pick a phone if several are paired), IPA_DEBUG=1 (verbose logs)";

static LOG: OnceLock<PathBuf> = OnceLock::new();

/// println, and append the line to renew.log, so scheduled runs leave a trace on every OS.
macro_rules! say {
    ($($t:tt)*) => {{
        let line = format!($($t)*);
        println!("{line}");
        crate::log(&line);
    }};
}

#[tokio::main]
async fn main() -> Result<(), Report> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        let dir = user_dir(true)?.join("ipa-renew");
        println!("{USAGE}\n\napps folder: {}", dir.join("apps").display());
        return Ok(());
    }
    if args.iter().any(|a| a == "--version") {
        println!("ipa-renew {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let dir = user_dir(true)?.join("ipa-renew");
    std::fs::create_dir_all(dir.join("apps"))?;
    if let Some(arg) = unknown_arg(&args) {
        bail!("unknown argument: {arg}\n\n{USAGE}");
    }
    let login = args.iter().any(|a| a == "--login");
    if args.iter().any(|a| a == "--install") {
        return install::install(&dir, login);
    }
    let force = login || args.iter().any(|a| a == "--force");
    let host = match args.iter().position(|a| a == "--host") {
        Some(i) => Some(args.get(i + 1).ok_or_else(|| report!("--host needs an address"))?.parse::<IpAddr>()?),
        None => None,
    };

    // ring, not aws-lc-rs: no C toolchain needed on Windows. Its provider is deprecated only for
    // lacking post-quantum key exchange, which Apple's endpoints don't need.
    #[allow(deprecated)]
    rustls::crypto::ring::default_provider().install_default().ok();
    isideload::init().ok();
    let level = if std::env::var_os("IPA_DEBUG").is_some() { LevelFilter::DEBUG } else { LevelFilter::WARN };
    tracing_subscriber::fmt().with_max_level(level).init();
    LOG.set(dir.join("renew.log")).ok();

    if login {
        sign::login(&dir.join("apple-id"))?;
    }
    let stamp = dir.join("last-renewed");
    let result = run(&dir, &stamp, force, host).await;
    if let Err(e) = &result {
        say!("failed: {}", first_line(e));
    }
    warn_if_expiring(&stamp, &result);
    result
}

fn unknown_arg(args: &[String]) -> Option<&str> {
    let mut expect_host = false;
    for arg in args {
        if expect_host {
            expect_host = false;
            continue;
        }
        match arg.as_str() {
            "--host" => expect_host = true,
            "--install" | "--force" | "--login" => {}
            _ => return Some(arg),
        }
    }
    None
}

#[cfg(test)]
mod argument_tests {
    use super::unknown_arg;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn accepts_known_flags_and_host_value() {
        assert_eq!(unknown_arg(&args(&["--force", "--host", "192.0.2.1"])), None);
    }

    #[test]
    fn rejects_unknown_flag_and_positional_argument() {
        assert_eq!(unknown_arg(&args(&["--froce"])), Some("--froce"));
        assert_eq!(unknown_arg(&args(&["unexpected"])), Some("unexpected"));
    }

    #[test]
    fn reports_missing_host_value_separately() {
        assert_eq!(unknown_arg(&args(&["--host"])), None);
    }
}

async fn run(dir: &Path, stamp: &Path, force: bool, host: Option<IpAddr>) -> Result<(), Report> {
    if let Some(age) = stamp_age(stamp).filter(|a| !force && *a < MIN_AGE) {
        println!("renewed {}h ago, nothing to do (use --force)", age.as_secs() / 3600);
        return Ok(());
    }

    let apps = apps(&dir.join("apps"))?;
    let script = dir.join("phone.py");
    std::fs::write(&script, PHONE_PY)?;

    // Where the phone was last seen on Wi-Fi: phone.py tries it first, since a dozing phone
    // answers a direct connection sooner than a Bonjour query.
    let last_seen = dir.join("last-address");
    let mut cmd = Command::new("uv");
    cmd.args(["run", "-q", "--no-project", "--python", "3.13", "--with", PYMOBILEDEVICE3, "python", "-I"])
        .arg(&script)
        .arg("session");
    match (host, std::fs::read_to_string(&last_seen)) {
        (Some(h), _) => cmd.args(["--host", &h.to_string()]),
        (None, Ok(ip)) if !ip.trim().is_empty() => cmd.args(["--hint", ip.trim()]),
        _ => &mut cmd,
    };
    let mut phone = Phone::start(cmd)?;

    let Some(found) = phone.found()? else {
        let (code, err) = phone.finish()?;
        if code == Some(OUT_OF_REACH) {
            say!("phone not on USB or this Wi-Fi, will try again later");
            return Ok(());
        }
        bail!("phone.py: {err}");
    };
    let (Some(udid), Some(via)) = (found["udid"].as_str(), found["via"].as_str()) else {
        bail!("phone.py printed {found}");
    };
    let ios = found["ios"].as_str().unwrap_or("?");
    match via {
        "usbmux" => say!("found the phone (iOS {ios}) through usbmuxd"),
        ip => {
            say!("found the phone (iOS {ios}) on Wi-Fi at {ip}");
            std::fs::write(&last_seen, ip)?;
        }
    }

    // phone.py keeps the connection (and so the phone) awake while we sign.
    let signed = sign::sign_all(&apps, udid, &dir.join("apple-id")).await;
    if let Ok(signed) = &signed {
        phone.install(signed)?;
    }
    let (code, err) = phone.finish()?;
    for dir in signed.iter().flatten() {
        std::fs::remove_dir_all(dir).ok();
    }
    signed?;
    if code != Some(0) {
        bail!("install failed: {err}");
    }
    std::fs::write(stamp, format!("{:?}\n", SystemTime::now()))?;
    say!("renewed {} apps for 7 days", apps.len());
    Ok(())
}

/// phone.py running in a session: it prints one JSON line once it has the phone, then installs
/// the app folders it is sent on stdin. Its stderr is collected on a thread so it can never fill up.
struct Phone {
    child: Child,
    stdout: BufReader<ChildStdout>,
    stderr: Option<std::thread::JoinHandle<String>>,
}

impl Phone {
    fn start(mut cmd: Command) -> Result<Self, Report> {
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("couldn't run uv: install it from https://docs.astral.sh/uv/")?;
        let mut err = child.stderr.take().unwrap();
        let stderr = std::thread::spawn(move || {
            let mut s = String::new();
            err.read_to_string(&mut s).ok();
            s
        });
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Ok(Phone { child, stdout, stderr: Some(stderr) })
    }

    /// What phone.py found, or None if it exited without finding the phone.
    fn found(&mut self) -> Result<Option<serde_json::Value>, Report> {
        let mut line = String::new();
        self.stdout.read_line(&mut line)?;
        Ok(if line.trim().is_empty() { None } else { Some(serde_json::from_str(&line)?) })
    }

    fn install(&mut self, apps: &[PathBuf]) -> Result<(), Report> {
        let mut stdin = self.child.stdin.take().unwrap();
        writeln!(stdin, "{}", serde_json::to_string(apps)?)?;
        Ok(())
    }

    /// Close stdin (an unsent install becomes "install nothing"), echo the rest of stdout, wait.
    /// Returns the exit code and the last stderr line (the exception, for a traceback).
    fn finish(mut self) -> Result<(Option<i32>, String), Report> {
        drop(self.child.stdin.take());
        let mut rest = String::new();
        self.stdout.read_to_string(&mut rest)?;
        print!("{rest}");
        let status = self.child.wait()?;
        let stderr = self.stderr.take().unwrap().join().unwrap_or_default();
        if std::env::var_os("IPA_DEBUG").is_some() || !status.success() && status.code() != Some(OUT_OF_REACH) {
            eprint!("{stderr}");
        }
        let last = stderr.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("exited without a message");
        Ok((status.code(), last.to_owned()))
    }
}

/// Every .ipa (a copy or a symlink) in the apps folder, sorted.
fn apps(dir: &Path) -> Result<Vec<PathBuf>, Report> {
    let mut apps: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ipa")))
        .collect();
    apps.sort();
    if apps.is_empty() {
        bail!("no .ipa files in {}", dir.display());
    }
    Ok(apps)
}

/// The per-user folder for app state (`state`) or app data, as each OS names it:
/// Linux ~/.local/state or ~/.local/share (XDG vars win), macOS ~/Library/Application Support,
/// Windows %LOCALAPPDATA% or %APPDATA%. Data is where iloader (a Tauri app) keeps data.json.
pub fn user_dir(state: bool) -> Result<PathBuf, Report> {
    let home = || std::env::home_dir().ok_or_else(|| report!("no home folder"));
    Ok(if cfg!(windows) {
        PathBuf::from(std::env::var(if state { "LOCALAPPDATA" } else { "APPDATA" })?)
    } else if cfg!(target_os = "macos") {
        home()?.join("Library/Application Support")
    } else {
        let (var, default) = if state { ("XDG_STATE_HOME", ".local/state") } else { ("XDG_DATA_HOME", ".local/share") };
        match std::env::var_os(var) {
            Some(v) => PathBuf::from(v),
            None => home()?.join(default),
        }
    })
}

fn stamp_age(stamp: &Path) -> Option<Duration> {
    std::fs::metadata(stamp).and_then(|m| m.modified()).ok()?.elapsed().ok()
}

/// The outermost message of an error report, without its tree drawing.
fn first_line(e: &Report) -> String {
    let line = e.to_string().lines().find(|l| !l.trim().is_empty()).unwrap_or("").to_owned();
    line.trim_start_matches([' ', '●']).trim_matches('"').to_owned()
}

/// Whatever this run did, nag on the desktop once the apps are a day from expiring.
fn warn_if_expiring(stamp: &Path, result: &Result<(), Report>) {
    let age = stamp_age(stamp);
    if age.is_some_and(|a| a < WARN_AGE) {
        return;
    }
    let since = age.map_or("never".into(), |a| format!("{} days ago", a.as_secs() / 86400));
    let why = match result {
        Err(e) => format!("Last attempt failed: {}", first_line(e)),
        Ok(()) => "The phone hasn't been on USB or this Wi-Fi.".into(),
    };
    notify(
        "Sideloaded iPhone apps expire soon",
        &format!("Last renewed {since}. {why} Connect the phone to this Wi-Fi or run `ipa-renew --force`."),
    );
}

/// A desktop notification with each OS's built-in tool. Best effort: failures are ignored.
fn notify(title: &str, body: &str) {
    let mut cmd = if cfg!(target_os = "macos") {
        let mut c = Command::new("osascript");
        c.args(["-e", "on run argv", "-e", "display notification (item 2 of argv) with title (item 1 of argv)"])
            .args(["-e", "end run", title, body]);
        c
    } else if cfg!(windows) {
        // A toast through Windows PowerShell's own app id, so nothing has to be registered.
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-Command", WINDOWS_TOAST]).env("IPA_TITLE", title).env("IPA_BODY", body);
        c
    } else {
        let mut c = Command::new("notify-send");
        c.args(["-u", "critical", "-a", "ipa-renew", title, body]);
        c
    };
    let _ = cmd.status();
}

const WINDOWS_TOAST: &str = "\
$m = [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime]
$x = $m::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02)
$t = $x.GetElementsByTagName('text'); $t[0].InnerText = $env:IPA_TITLE; $t[1].InnerText = $env:IPA_BODY
$m::CreateToastNotifier('{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe').Show([Windows.UI.Notifications.ToastNotification]::new($x))";

fn log(line: &str) {
    let Some(path) = LOG.get() else { return };
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        // ponytail: never rotated; one line per renewal attempt is a few hundred KB a year.
        let _ = writeln!(f, "{} {line}", utc(secs));
    }
}

/// "YYYY-MM-DD HH:MMZ" for a Unix time (Howard Hinnant's civil-from-days).
fn utc(secs: u64) -> String {
    let (days, rem) = ((secs / 86400) as i64, secs % 86400);
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y}-{m:02}-{d:02} {:02}:{:02}Z", rem / 3600, rem % 3600 / 60)
}

#[test]
fn utc_formats() {
    assert_eq!(utc(0), "1970-01-01 00:00Z");
    assert_eq!(utc(951_782_400), "2000-02-29 00:00Z");
    assert_eq!(utc(1_798_675_200 + 13 * 3600 + 5 * 60), "2026-12-31 13:05Z");
}
