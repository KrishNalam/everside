//! Signing with a fresh 7-day profile, using the Apple ID login iloader saved in the keyring.

use std::{io::IsTerminal, path::PathBuf};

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

/// Everything below mirrors iloader's settings, so Apple sees the same trusted "Mac"
/// (no 2FA) and the same development cert is reused instead of a new one being made.
const ILOADER: &str = "iloader";

/// Returns one signed `.app` folder per input IPA, in the same order.
pub async fn sign_all(apps: &[PathBuf], udid: &str) -> Result<Vec<PathBuf>, Report> {
    let ids: serde_json::Value = serde_json::from_slice(&std::fs::read(
        std::env::var("HOME")? + "/.local/share/me.nabdev.iloader/data.json",
    )?)?;
    let email = ids["ids"][0]
        .as_str()
        .ok_or_else(|| report!("no Apple ID saved in iloader: log in there once with \"save credentials\""))?
        .to_lowercase();
    let password = keyring::Entry::new(ILOADER, &email)?.get_password()?;

    let anisette = RemoteV3AnisetteProvider::default_provider()?
        .set_serial_number("0".into())
        .set_storage(Box::new(KeyringStorage::new(ILOADER.into())))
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
        .storage(Box::new(KeyringStorage::new(ILOADER.into())))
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
