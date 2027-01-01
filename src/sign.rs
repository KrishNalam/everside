//! Signing with a fresh 7-day profile, using the Apple ID login saved in the keyring or in a private folder.

use std::{
    io::{IsTerminal, Write},
    path::{Path, PathBuf},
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
        fs_storage::FsStorage,
        keyring_storage::KeyringStorage,
        storage::SideloadingStorage,
    },
};
use rootcause::prelude::*;

/// Everything below mirrors iloader's settings, so Apple sees the same trusted "Mac"
/// (no 2FA) and the same development cert is reused instead of a new one being made.
const ILOADER: &str = "iloader";

/// Where `--no-keyring` keeps the login, certificate and trusted-Mac data. It's in use if it exists.
fn private_folder(dir: &Path) -> Option<PathBuf> {
    Some(dir.join("secrets")).filter(|d| d.is_dir())
}

/// Create the private folder if needed. Returns whether it still needs a login.
#[cfg(target_os = "linux")]
pub fn use_private_folder(dir: &Path) -> Result<bool, Report> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    if let Some(folder) = private_folder(dir) {
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
        return Ok(!dir.join("secrets/password").exists());
    }
    std::fs::DirBuilder::new().mode(0o700).create(dir.join("secrets"))?;
    Ok(true)
}

#[cfg(not(target_os = "linux"))]
pub fn use_private_folder(_: &Path) -> Result<bool, Report> {
    bail!("--no-keyring is only for Linux: this system always has a keychain")
}

fn storage(dir: &Path) -> Box<dyn SideloadingStorage> {
    match private_folder(dir) {
        Some(folder) => Box::new(FsStorage::new(folder)),
        None => Box::new(KeyringStorage::new(ILOADER.into())),
    }
}

fn password(dir: &Path, email: &str) -> Result<String, Report> {
    Ok(match private_folder(dir) {
        Some(folder) => std::fs::read_to_string(folder.join("password"))?,
        None => keyring::Entry::new(ILOADER, email)?.get_password()?,
    })
}

/// One result per input IPA, in the same order: its signed `.app` folder, or why it couldn't be
/// signed. Failing to log in fails them all.
pub async fn sign_all(apps: &[PathBuf], udid: &str, dir: &Path) -> Result<Vec<Result<PathBuf, Report>>, Report> {
    let email = apple_id(dir)?;
    let password = password(dir, &email)
        .context("no saved Apple ID password: run `ipa-renew --login` in a terminal")?;

    let anisette = RemoteV3AnisetteProvider::default_provider()?
        .set_serial_number("0".into())
        .set_storage(storage(dir))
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
        .machine_name(ILOADER.into())
        .storage(storage(dir))
        .extensions_behavior(ExtensionsBehaviorSelection::Fixed(ExtensionsBehavior::ReuseMain))
        // Never revoke certs unattended: that would kill apps signed by them.
        .max_certs_behavior(MaxCertsBehavior::Error)
        .build();

    let mut signed = Vec::new();
    for app in apps {
        println!("signing {}...", app.file_name().unwrap().to_string_lossy());
        let result = sideloader
            .sign_app(app.clone(), None, None::<fn(f32) -> std::future::Ready<()>>, None, Some(udid))
            .await;
        signed.push(result.map(|(folder, _)| folder));
    }
    Ok(signed)
}

/// The Apple ID saved by `--login`, else the first one iloader saved.
pub fn apple_id(dir: &Path) -> Result<String, Report> {
    if let Ok(email) = std::fs::read_to_string(dir.join("apple-id")) {
        return Ok(email.trim().to_owned());
    }
    let ids: serde_json::Value = serde_json::from_slice(
        &std::fs::read(crate::user_dir(false)?.join("me.nabdev.iloader/data.json"))
            .context("no Apple ID saved: run `ipa-renew --login` in a terminal")?,
    )?;
    Ok(ids["ids"][0].as_str().ok_or_else(|| report!("no Apple ID saved: run `ipa-renew --login`"))?.to_lowercase())
}

/// Ask for the Apple ID and password, and save them where iloader keeps them (the OS keychain),
/// so iloader and ipa-renew share one login, or in the private folder. The next sign-in checks them for real.
pub fn login(dir: &Path) -> Result<(), Report> {
    if !std::io::stdin().is_terminal() {
        bail!("--login needs a terminal");
    }
    print!("Apple ID email: ");
    std::io::stdout().flush()?;
    let mut email = String::new();
    std::io::stdin().read_line(&mut email)?;
    let email = email.trim().to_lowercase();

    let password = rpassword::prompt_password("Password (hidden): ")?;
    match private_folder(dir) {
        Some(folder) => std::fs::write(folder.join("password"), password)?,
        None => keyring::Entry::new(ILOADER, &email)?.set_password(&password).context(
            "couldn't save the password in the keyring. On Linux without a desktop, add --no-keyring",
        )?,
    }
    std::fs::write(dir.join("apple-id"), format!("{email}\n"))?;
    Ok(())
}
