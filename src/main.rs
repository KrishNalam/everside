//! Re-sign and reinstall free-account (7-day) sideloaded apps from this Linux box.
//! Reuses iloader's saved login, device trust and cert (keyring service "iloader"),
//! so it runs unattended. Installs over USB if plugged in, else over home Wi-Fi.
//!
//! Signing: isideload. Installing: install.py (pymobiledevice3), see why in that file.

use std::{
    io::IsTerminal,
    net::IpAddr,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use idevice::{
    IdeviceService,
    lockdown::LockdownClient,
    pairing_file::PairingFile,
    provider::TcpProvider,
    usbmuxd::UsbmuxdConnection,
};
use isideload::{
    anisette::{AnisetteClientInfo, remote_v3::RemoteV3AnisetteProvider},
    auth::apple_account::{AppleAccount, TwoFactorCallbackParams, TwoFactorCallbackResponse},
    dev::developer_session::DeveloperSession,
    sideload::{
        SideloaderBuilder, TeamSelection,
        builder::{ExtensionsBehavior, ExtensionsBehaviorSelection, MaxCertsBehavior},
    },
    util::{
        callbacks::{ExtensionsBehaviorCallbackBox, MaxCertsCallbackBox},
        keyring_storage::KeyringStorage,
    },
};
use rootcause::prelude::*;
use tracing_subscriber::filter::LevelFilter;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
// Renewing more often than this is pointless; the timer calls us every few hours.
const MIN_AGE: Duration = Duration::from_secs(4 * 24 * 3600);
// Free signing lasts 7 days; warn a day before.
const WARN_AGE: Duration = Duration::from_secs(6 * 24 * 3600);

#[tokio::main]
async fn main() -> Result<(), Report> {
    rustls::crypto::ring::default_provider().install_default().ok();
    isideload::init().ok();
    let level = if std::env::var_os("IPA_DEBUG").is_some() { LevelFilter::DEBUG } else { LevelFilter::WARN };
    tracing_subscriber::fmt().with_max_level(level).init();

    let stamp = Path::new(ROOT).join("last-renewed");
    let result = run(&stamp).await;

    // Whatever happened, nag if the apps are about to expire.
    let age = stamp_age(&stamp);
    if age.is_none_or(|a| a >= WARN_AGE) {
        let since = age.map_or("never".into(), |a| format!("{} days ago", a.as_secs() / 86400));
        let why = match &result {
            Err(e) => format!("Last attempt failed: {}", e.to_string().lines().find(|l| !l.trim().is_empty()).unwrap_or("")),
            Ok(()) => "Phone hasn't been on USB or home Wi-Fi.".into(),
        };
        let _ = std::process::Command::new("notify-send")
            .args(["-u", "critical", "-a", "ipa-renew", "Sideloaded iPhone apps expire soon"])
            .arg(format!("Last renewed {since}. {why} Connect the phone to home Wi-Fi or run `ipa-renew --force`."))
            .status();
    }
    result
}

fn stamp_age(stamp: &Path) -> Option<Duration> {
    std::fs::metadata(stamp).and_then(|m| m.modified()).ok()?.elapsed().ok()
}

/// The paired phone: the one pairing record in /var/lib/lockdown, or $IPA_UDID if there are several.
fn udid() -> Result<String, Report> {
    if let Ok(u) = std::env::var("IPA_UDID") {
        return Ok(u);
    }
    let found: Vec<String> = std::fs::read_dir("/var/lib/lockdown")?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter_map(|n| n.strip_suffix(".plist").map(str::to_owned))
        .filter(|n| n != "SystemConfiguration")
        .collect();
    match found.as_slice() {
        [one] => Ok(one.clone()),
        [] => bail!("no paired iPhone in /var/lib/lockdown: plug it in and run `idevicepair pair`"),
        _ => bail!("several paired devices, set IPA_UDID to one of: {}", found.join(", ")),
    }
}

async fn run(stamp: &Path) -> Result<(), Report> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let force = args.iter().any(|a| a == "--force");
    let host = args.iter().position(|a| a == "--host").and_then(|i| args.get(i + 1));

    if !force {
        if let Some(age) = stamp_age(stamp) {
            if age < MIN_AGE {
                println!("renewed {}h ago, nothing to do (use --force)", age.as_secs() / 3600);
                return Ok(());
            }
        }
    }

    let mut apps: Vec<PathBuf> = std::fs::read_dir(Path::new(ROOT).join("apps"))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "ipa"))
        .collect();
    apps.sort();
    if apps.is_empty() {
        bail!("no .ipa files in {ROOT}/apps");
    }
    let udid = udid()?;

    // Find the phone before bothering Apple: USB first (unless --host), then home Wi-Fi.
    let target = if host.is_none() && on_usb(&udid).await {
        println!("phone found over USB");
        "usb".to_string()
    } else {
        let ip = match host {
            Some(h) => h.parse::<IpAddr>()?,
            None => match lan_ip_from_tailscale().await {
                Some(ip) => ip,
                None => {
                    println!("phone not on USB and not on home Wi-Fi, will try again later");
                    return Ok(());
                }
            },
        };
        let pairing_file = PairingFile::read_from_file(format!("/var/lib/lockdown/{udid}.plist"))?;
        let provider = TcpProvider { addr: ip, scope_id: None, pairing_file: pairing_file.clone(), label: "ipa-renew".into() };
        LockdownClient::connect(&provider).await?.start_session(&pairing_file).await
            .context(format!("phone at {ip} refused a session (only home Wi-Fi works, not Tailscale)"))?;
        println!("phone found on Wi-Fi at {ip}");
        ip.to_string()
    };

    let signed = sign_all(&apps, &udid).await?;
    let status = tokio::process::Command::new("uv")
        .args(["run", "-q", "--with", "pymobiledevice3==11.82.0", "python", "-I"])
        .arg(Path::new(ROOT).join("install.py"))
        .arg(&udid)
        .arg(&target)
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

async fn on_usb(udid: &str) -> bool {
    match UsbmuxdConnection::default().await {
        Ok(mut mux) => mux.get_devices().await.is_ok_and(|d| d.iter().any(|d| d.udid == udid)),
        Err(_) => false,
    }
}

/// Tailscale reports a peer's direct LAN endpoint ("CurAddr") when both sides share a network.
/// Only a private address means the phone is on home Wi-Fi, which is the only path lockdown accepts.
async fn lan_ip_from_tailscale() -> Option<IpAddr> {
    let out = tokio::process::Command::new("tailscale").args(["status", "--json"]).output().await.ok()?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    v["Peer"].as_object()?.values().find_map(|p| {
        if p["OS"] != "iOS" || p["Online"] != true {
            return None;
        }
        let addr = p["CurAddr"].as_str()?.rsplit_once(':')?.0.trim_matches(['[', ']']);
        match addr.parse::<IpAddr>().ok()? {
            IpAddr::V4(v4) if v4.is_private() => Some(IpAddr::V4(v4)),
            _ => None,
        }
    })
}

/// Log in with iloader's saved credentials and sign every app with a fresh 7-day profile.
async fn sign_all(apps: &[PathBuf], udid: &str) -> Result<Vec<PathBuf>, Report> {
    let ids: serde_json::Value = serde_json::from_slice(&std::fs::read(
        std::env::var("HOME")? + "/.local/share/me.nabdev.iloader/data.json",
    )?)?;
    let email = ids["ids"][0].as_str().ok_or_else(|| report!("no Apple ID saved in iloader"))?.to_lowercase();
    let password = keyring::Entry::new("iloader", &email)?.get_password()?;

    // Same settings as iloader, so Apple sees the same trusted "Mac" and no 2FA is asked.
    let anisette = RemoteV3AnisetteProvider::default_provider()?
        .set_serial_number("0".into())
        .set_storage(Box::new(KeyringStorage::new("iloader".into())))
        .set_client_info_override(Some(AnisetteClientInfo {
            client_info: "<MacBookPro17,1> <Mac OS X;27.2.1;26B131> <com.apple.AuthKit/1 (com.apple.akd/1.0)>".into(),
            user_agent: "akd/1.0 CFNetwork/3896.200.61 Darwin/27.2.0".into(),
        }))
        .set_url("https://mac-ani.jkcoxson.com");

    let tfa = async |_: TwoFactorCallbackParams| -> Result<TwoFactorCallbackResponse, Report> {
        if !std::io::stdin().is_terminal() {
            eprintln!("Apple wants a 2FA code: run `ipa-renew --force` in a terminal once");
            return Ok(TwoFactorCallbackResponse::Abort);
        }
        println!("Enter the 2FA code sent to your devices:");
        let mut code = String::new();
        std::io::stdin().read_line(&mut code)?;
        Ok(TwoFactorCallbackResponse::SubmitCode(code.trim().into()))
    };

    let mut account = AppleAccount::builder(&email).anisette_provider(anisette).login(&password, tfa).await?;
    let session = DeveloperSession::from_account(&mut account).await?;
    let mut sideloader = SideloaderBuilder::<MaxCertsCallbackBox, ExtensionsBehaviorCallbackBox>::new(session, email)
        .team_selection(TeamSelection::First)
        .machine_name("iloader".into())
        .storage(Box::new(KeyringStorage::new("iloader".into())))
        .extensions_behavior(ExtensionsBehaviorSelection::Fixed(ExtensionsBehavior::ReuseMain))
        // Never revoke certs unattended: that would kill apps signed by them.
        .max_certs_behavior(MaxCertsBehavior::Error)
        .build();

    let mut signed = Vec::new();
    for app in apps {
        println!("signing {}...", app.file_name().unwrap().to_string_lossy());
        let (dir, _) = sideloader
            .sign_app(app.clone(), None, false, None::<fn(f32) -> std::future::Ready<()>>, None, Some(udid))
            .await
            .context(format!("signing {} failed", app.display()))?;
        signed.push(dir);
    }
    Ok(signed)
}
