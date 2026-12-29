//! Re-sign and reinstall free-account (7-day) sideloaded iPhone apps from Linux,
//! over USB or home Wi-Fi, with no store app on the phone. See README.md.

mod device;
mod sign;

use std::{
    net::IpAddr,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use rootcause::prelude::*;
use tracing_subscriber::filter::LevelFilter;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
// Renewing more often than this is pointless; cron calls us every 2 hours.
const MIN_AGE: Duration = Duration::from_secs(4 * 24 * 3600);
// Free signing lasts 7 days; warn a day before.
const WARN_AGE: Duration = Duration::from_secs(6 * 24 * 3600);

const USAGE: &str = "\
usage: ipa-renew [--force] [--login] [--host <ip>]

Re-signs every .ipa in apps/ and reinstalls it on the paired iPhone (USB or home Wi-Fi).
Does nothing if the last renewal is under 4 days old, unless --force.

  --force        renew now regardless of age
  --login        ask for your Apple ID and password (and 2FA code), save them, then renew now
  --host <ip>    reach the phone at this address instead of USB/Tailscale discovery

env: IPA_UDID (pick a phone if several are paired), IPA_DEBUG=1 (verbose logs)";

#[tokio::main]
async fn main() -> Result<(), Report> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return Ok(());
    }
    let login = args.iter().any(|a| a == "--login");
    let force = login || args.iter().any(|a| a == "--force");
    let host = match args.iter().position(|a| a == "--host") {
        Some(i) => Some(args.get(i + 1).ok_or_else(|| report!("--host needs an address"))?.parse::<IpAddr>()?),
        None => None,
    };

    rustls::crypto::ring::default_provider().install_default().ok();
    isideload::init().ok();
    let level = if std::env::var_os("IPA_DEBUG").is_some() { LevelFilter::DEBUG } else { LevelFilter::WARN };
    tracing_subscriber::fmt().with_max_level(level).init();

    if login {
        sign::login(&state_dir()?.join("apple-id"))?;
    }
    let stamp = state_dir()?.join("last-renewed");
    let result = run(&stamp, force, host).await;
    warn_if_expiring(&stamp, &result);
    result
}

async fn run(stamp: &Path, force: bool, host: Option<IpAddr>) -> Result<(), Report> {
    if let Some(age) = stamp_age(stamp).filter(|a| !force && *a < MIN_AGE) {
        println!("renewed {}h ago, nothing to do (use --force)", age.as_secs() / 3600);
        return Ok(());
    }

    let apps = apps()?;
    let udid = device::udid()?;
    let Some(target) = device::find(&udid, host).await? else {
        println!("phone not on USB and not on home Wi-Fi, will try again later");
        return Ok(());
    };
    match &target {
        device::Target::Usb => println!("phone found over USB"),
        device::Target::Wifi(ip) => println!("phone found on Wi-Fi at {ip}"),
    }

    let signed = sign::sign_all(&apps, &udid, &state_dir()?.join("apple-id")).await?;
    let status = tokio::process::Command::new("uv")
        .args(["run", "-q", "--with", "pymobiledevice3==11.82.0", "python", "-I"])
        .arg(Path::new(ROOT).join("scripts/install.py"))
        .arg(&udid)
        .arg(target.arg())
        .args(&signed)
        .status()
        .await?;
    for dir in &signed {
        std::fs::remove_dir_all(dir).ok();
    }
    if !status.success() {
        bail!("install failed");
    }
    std::fs::write(stamp, format!("{:?}\n", SystemTime::now()))?;
    println!("all {} apps renewed for 7 days", apps.len());
    Ok(())
}

/// Every .ipa (usually a symlink) in apps/, sorted.
fn apps() -> Result<Vec<PathBuf>, Report> {
    let mut apps: Vec<PathBuf> = std::fs::read_dir(Path::new(ROOT).join("apps"))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "ipa"))
        .collect();
    apps.sort();
    if apps.is_empty() {
        bail!("no .ipa files in {ROOT}/apps");
    }
    Ok(apps)
}

/// ~/.local/state/ipa-renew (or $XDG_STATE_HOME/ipa-renew): the last-renewed stamp lives here.
fn state_dir() -> Result<PathBuf, Report> {
    let base = std::env::var("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|_| std::env::var("HOME").map(|h| Path::new(&h).join(".local/state")))?;
    let dir = base.join("ipa-renew");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn stamp_age(stamp: &Path) -> Option<Duration> {
    std::fs::metadata(stamp).and_then(|m| m.modified()).ok()?.elapsed().ok()
}

/// Whatever this run did, nag on the desktop once the apps are a day from expiring.
fn warn_if_expiring(stamp: &Path, result: &Result<(), Report>) {
    let age = stamp_age(stamp);
    if age.is_some_and(|a| a < WARN_AGE) {
        return;
    }
    let since = age.map_or("never".into(), |a| format!("{} days ago", a.as_secs() / 86400));
    let why = match result {
        Err(e) => format!("Last attempt failed: {}", e.to_string().lines().find(|l| !l.trim().is_empty()).unwrap_or("")),
        Ok(()) => "Phone hasn't been on USB or home Wi-Fi.".into(),
    };
    let _ = std::process::Command::new("notify-send")
        .args(["-u", "critical", "-a", "ipa-renew", "Sideloaded iPhone apps expire soon"])
        .arg(format!("Last renewed {since}. {why} Connect the phone to home Wi-Fi or run `ipa-renew --force`."))
        .status();
}
