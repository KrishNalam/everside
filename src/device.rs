//! Finding the paired iPhone: over USB, or on home Wi-Fi via the LAN address Tailscale reports.

use std::net::IpAddr;

use idevice::{
    IdeviceService, lockdown::LockdownClient, pairing_file::PairingFile, provider::TcpProvider,
    usbmuxd::UsbmuxdConnection,
};
use rootcause::prelude::*;

/// Where install.py should reach the phone.
pub enum Target {
    Usb,
    Wifi(IpAddr),
}

impl Target {
    pub fn arg(&self) -> String {
        match self {
            Target::Usb => "usb".into(),
            Target::Wifi(ip) => ip.to_string(),
        }
    }
}

/// The paired phone: the one pairing record in /var/lib/lockdown, or $IPA_UDID if there are several.
pub fn udid() -> Result<String, Report> {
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

/// USB first (unless `host` is given), then home Wi-Fi. `None` means the phone is out of reach.
/// A Wi-Fi target is checked with a real lockdown session, so we never bother Apple for nothing.
pub async fn find(udid: &str, host: Option<IpAddr>) -> Result<Option<Target>, Report> {
    if host.is_none() && on_usb(udid).await {
        return Ok(Some(Target::Usb));
    }
    let Some(ip) = host.or(lan_ip_from_tailscale().await) else {
        return Ok(None);
    };
    let pairing_file = PairingFile::read_from_file(format!("/var/lib/lockdown/{udid}.plist"))?;
    let provider = TcpProvider { addr: ip, scope_id: None, pairing_file: pairing_file.clone(), label: "ipa-renew".into() };
    LockdownClient::connect(&provider)
        .await?
        .start_session(&pairing_file)
        .await
        .context(format!("phone at {ip} refused a session (only home Wi-Fi works, not Tailscale)"))?;
    Ok(Some(Target::Wifi(ip)))
}

async fn on_usb(udid: &str) -> bool {
    match UsbmuxdConnection::default().await {
        Ok(mut mux) => mux.get_devices().await.is_ok_and(|d| d.iter().any(|d| d.udid == udid)),
        Err(_) => false,
    }
}

/// Tailscale reports a peer's direct LAN endpoint ("CurAddr") when both sides share a network.
/// Only a private address means the phone is on home Wi-Fi, which is the only path lockdown accepts.
/// CurAddr is empty while the tunnel is idle, so ping the phone first to bring the direct path up.
async fn lan_ip_from_tailscale() -> Option<IpAddr> {
    let peer = ios_peer().await?;
    if peer["CurAddr"].as_str().is_none_or(str::is_empty) {
        let ts_ip = peer["TailscaleIPs"][0].as_str()?.to_owned();
        // --until-direct (the default) stops as soon as the direct path is up.
        let _ = tokio::process::Command::new("tailscale").args(["ping", "-c", "5", &ts_ip]).output().await;
    }
    let addr = ios_peer().await?["CurAddr"].as_str()?.rsplit_once(':')?.0.trim_matches(['[', ']']).to_owned();
    match addr.parse::<IpAddr>().ok()? {
        IpAddr::V4(v4) if v4.is_private() => Some(IpAddr::V4(v4)),
        _ => None,
    }
}

/// The online iPhone in `tailscale status`.
async fn ios_peer() -> Option<serde_json::Value> {
    let out = tokio::process::Command::new("tailscale").args(["status", "--json"]).output().await.ok()?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    v["Peer"].as_object()?.values().find(|p| p["OS"] == "iOS" && p["Online"] == true).cloned()
}
