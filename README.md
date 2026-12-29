# ipa-renew

Keep free-Apple-ID sideloaded iPhone apps alive from a Linux box, with **no store app on the phone**.

Apps sideloaded with a free Apple ID stop opening after 7 days. AltStore needs a computer running AltServer, and SideStore needs its own app plus a VPN on the phone. `ipa-renew` does the job from Linux instead: every couple of hours it checks whether the phone is plugged in or on home Wi-Fi. If the last renewal is 4 or more days old, it re-signs every app with a fresh 7-day profile and reinstalls it. App data is kept.

```
cron (every 2h)
   │
   ▼
ipa-renew ── renewed < 4 days ago? ──► exit
   │
   ├─ find phone ── USB (usbmuxd)
   │               └─ home Wi-Fi (LAN IP from `tailscale status`)
   │
   ├─ sign  ── isideload, using the Apple ID login iloader saved in the keyring
   │
   └─ install ── scripts/install.py (pymobiledevice3)
```

## Requirements

- Linux with `usbmuxd` and `libimobiledevice` (`idevicepair`)
- [Rust](https://rustup.rs) to build, and [uv](https://docs.astral.sh/uv/) (runs the installer with a pinned pymobiledevice3)
- An Apple ID login, saved once with `ipa-renew --login` (or with [iloader](https://iloader.app) and **save credentials** on; both use the same keyring entry)
- [Tailscale](https://tailscale.com) on the phone and the Linux box, only needed for Wi-Fi renewals
- A desktop session with a Secret Service keyring (GNOME Keyring, KWallet); the login is stored there

## Setup

1. **Log in to Apple once:** run `ipa-renew --login` in a terminal after the other steps. It asks for your Apple ID, password and 2FA code, saves them in the keyring, and renews. Later runs reuse the login, the device trust that skips 2FA, and the signing cert, so they never ask for anything. A login saved by iloader works too.

2. **Pair the phone over USB, once**, then allow Wi-Fi connections:
   ```sh
   idevicepair pair
   uvx pymobiledevice3 lockdown wifi-connections on
   ```

3. **Build and link it:**
   ```sh
   cargo build --release
   ln -s "$PWD/target/release/ipa-renew" ~/.local/bin/ipa-renew
   ```

4. **Add your apps.** Link each IPA into `apps/` (ignored by git):
   ```sh
   ln -s ~/Projects/IPA/instagram/Instagram-SCInsta-noext.ipa apps/instagram.ipa
   ```
   A free account allows **3 sideloaded apps at once** (counting any other sideloaded apps, such as SideStore).

5. **Schedule it** with `crontab -e`:
   ```cron
   0 */2 * * * DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus PATH=$HOME/.local/bin:/usr/bin:/bin flock -n /tmp/ipa-renew.lock $HOME/Projects/IPA/renew/target/release/ipa-renew >> $HOME/.local/state/ipa-renew/renew.log 2>&1
   ```
   `DBUS_SESSION_BUS_ADDRESS` lets cron reach the keyring and send notifications. Replace `1000` with your `id -u`. `flock` stops two runs from overlapping.

## Usage

```sh
ipa-renew                 # renew if the last renewal is 4+ days old (what cron runs)
ipa-renew --force         # renew now
ipa-renew --login         # save a new Apple ID / password (asks for 2FA), then renew now
ipa-renew --host 1.2.3.4  # reach the phone at this address instead of USB/Tailscale discovery
ipa-renew --help
```

From anywhere, while the phone is on home Wi-Fi: `ssh <linux-box> ipa-renew --force`.

| Env var | Purpose |
|---|---|
| `IPA_UDID` | Pick the phone when several are paired (otherwise the single record in `/var/lib/lockdown` is used) |
| `IPA_DEBUG=1` | Verbose logs, including every lockdown and Apple request |

**State:** `~/.local/state/ipa-renew/last-renewed` (time of the last success) and `renew.log` (cron output).

**Expiry warning:** if the last successful renewal is 6+ days old, each run sends a critical desktop notification saying why it couldn't renew.

## Limitations

- **Home Wi-Fi or USB only, not over Tailscale from elsewhere.** The phone accepts the TCP connection on its Tailscale IP, but iOS hangs up as soon as a paired lockdown session starts. Two independent libraries behave the same way. Tailscale is only used to learn the phone's current LAN address. A renewal lasts 7 days, so the phone has to be home about once every 5 days.
- **Needs your desktop session.** The Apple login lives in the session keyring, so cron renewals only work while you're logged in.
- **Apple's free-account limits apply:** 7-day profiles, 3 active apps, 10 new app IDs per week.
- **Certs are never revoked automatically.** If Apple says the cert limit is reached, the run fails instead of revoking certs, because revoking would break apps signed with them. Free up a cert in iloader.

## Troubleshooting

| Message | Fix |
|---|---|
| `phone not on USB and not on home Wi-Fi` | Plug it in, or connect it to home Wi-Fi with Tailscale on |
| `refused a session (only home Wi-Fi works, not Tailscale)` | Phone isn't on the LAN; Tailscale alone isn't enough |
| `Apple wants a 2FA code` | Apple stopped trusting the device: run `ipa-renew --force` in a terminal and enter the code |
| `no paired iPhone in /var/lib/lockdown` | Plug the phone in and run `idevicepair pair` |
| keyring / `NoEntry` errors, or `Your account information was entered incorrectly` | Run `ipa-renew --login` in a terminal |

## Layout

```
src/main.rs         CLI, 4-day schedule, expiry notification
src/device.rs       find the phone: USB, or home Wi-Fi via Tailscale's LAN address
src/sign.rs         Apple ID login (--login, or iloader's saved credentials) and signing
scripts/install.py  install signed apps with pymobiledevice3
apps/               your IPAs, as symlinks (not in git)
```

## Why two languages

- **Signing:** done in Rust with isideload, the library iloader is built on. It talks to Apple's developer services, handles anisette, and re-signs nested bundles.
- **Installing:** done by pymobiledevice3. idevice (isideload's device library) can open the file-transfer service over Wi-Fi, but iOS 27 drops that connection right after the TLS handshake. pymobiledevice3's connection works.
- `install.py` patches one pymobiledevice3 quirk: over TCP it can't read the iOS version before the session starts, so it sends the pre-iOS-7 `ValidatePair` request, and modern iOS answers that by hanging up.

## Credits

[isideload](https://github.com/nab138/isideload) and [iloader](https://github.com/nab138/iloader) by nab138, [idevice](https://github.com/jkcoxson/idevice) by jkcoxson, [pymobiledevice3](https://github.com/doronz88/pymobiledevice3) by doronz88.
