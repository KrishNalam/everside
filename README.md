# ipa-renew

Keeps free-Apple-ID (7-day) sideloaded iPhone apps alive from a Linux box, with no store app on the phone.
It re-signs every `.ipa` in `apps/` and reinstalls it on the phone (app data is kept), over USB or home Wi-Fi.

- **Signing:** [isideload](https://github.com/nab138/isideload), reusing the Apple ID login, device trust and cert that [iloader](https://iloader.app) saved in the keyring. No password or 2FA prompts.
- **Installing:** `install.py` via [pymobiledevice3](https://github.com/doronz88/pymobiledevice3). idevice's file transfer over Wi-Fi gets dropped by iOS 27.
- **Finding the phone:** USB first, otherwise the LAN address Tailscale reports for it. Sessions over the Tailscale IP itself are refused by iOS, so the phone has to be on home Wi-Fi.
- **Warning:** a desktop notification fires if the last successful renewal is 6+ days old.

## Setup

1. Log in once with iloader (saves credentials) and pair the phone over USB: `idevicepair pair`, then turn on Wi-Fi connections (`pymobiledevice3 lockdown wifi-connections on`).
2. `cargo build --release`, and link IPAs into `apps/` (`ln -s ~/path/App.ipa apps/`). Free accounts allow 3 apps.
3. Cron, every 2 hours (renews when the last renewal is 4+ days old):
   ```
   0 */2 * * * DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus PATH=$HOME/.local/bin:/usr/bin:/bin flock -n /tmp/ipa-renew.lock $HOME/Projects/IPA/renew/target/release/ipa-renew >> $HOME/Projects/IPA/renew/renew.log 2>&1
   ```

Renew right now: `ipa-renew --force`. Specific address: `--host <ip>`. Several paired devices: set `IPA_UDID`.
