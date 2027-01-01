# Everside: auto-refresh sideloaded iPhone apps

**Auto-refresh your sideloaded iPhone apps before the 7 days run out, whenever your phone is home.**

Apps you sideload with a free Apple ID stop opening after 7 days. Everside is a small program that runs in the background on your computer (Windows, macOS or Linux). Every 30 minutes it checks whether your iPhone is plugged in or on the same Wi-Fi. Any app last renewed 4 or more days ago gets a fresh 7-day profile, usually in seconds and without reinstalling it. Your app data is kept. To add or update an app, just drop its `.ipa` in a folder. You never have to touch the phone.

There is **nothing to install on the iPhone**: no store app, no VPN, no profile.

```
every 30 min (Task Scheduler / launchd / systemd)
   │
   ▼
everside ── every app renewed < 4 days ago? ──► exit
   │
   ├─ find the phone ── USB, or Wi-Fi through usbmuxd (Finder / Apple Devices Wi-Fi sync)
   │                  └─ same Wi-Fi via Bonjour (_apple-mobdev2._tcp), last address first
   │
   ├─ sign ──── your Apple ID, saved once in the OS keychain (isideload)
   │
   └─ send ──── just the new profile if the phone has the same app, else the whole app (pymobiledevice3)
```

## Why another one?

Tools for this already exist:

| | Auto-renews on home Wi-Fi | Nothing on the phone | Open source | Windows | macOS | Linux |
|---|:-:|:-:|:-:|:-:|:-:|:-:|
| [AltStore](https://altstore.io) + AltServer | ✅ | ❌ needs the AltStore app | ✅ | ✅ | ✅ | ❌ |
| [SideStore](https://sidestore.io) | ✅ (on the phone itself) | ❌ needs SideStore + a VPN app | ✅ | – | – | – |
| [Sideloadly](https://sideloadly.io) daemon | ✅ | ✅ | ❌ | ✅ | ✅ | ❌ |
| [iloader](https://iloader.app) | ❌ (installs by hand) | ✅ | ✅ | ✅ | ✅ | ✅ |
| [Impactor](https://github.com/claration/impactor) | ✅ (USB only on Linux) | ✅ | ✅ | ✅ | ✅ | ✅ |
| [Sidelight](https://github.com/second-light/Sidelight) | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| **Everside** | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |

The closest is Sidelight, a full sideloading app with a GUI. It does much more: app updates, Apple TV, and refreshing away from home. If you want a window to click in, use that.

Everside is for a computer you want to set up once and forget, like a home server or a [Raspberry Pi](#raspberry-pi-or-a-server-without-a-desktop). It is one small command-line program with no GUI and nothing kept running: the OS scheduler starts it, it does its check, and it exits.

> **Status:** tested with a real iPhone on Linux. The Windows and macOS builds pass CI but haven't been tried with a real phone yet. If you run one, please [say how it went](../../issues/new/choose).

## What you need

- An iPhone and a computer on the same Wi-Fi (or a cable).
- A free Apple ID. Apple's free-account limits apply: 7-day profiles, **3 sideloaded apps at once** (counting SideStore and the like), and 10 new app IDs a week.
- [uv](https://docs.astral.sh/uv/getting-started/installation/), which installs and runs the iPhone side (pymobiledevice3) for you.
- The `.ipa` files you want to keep alive.

## Install

Download the binary for your computer from [Releases](../../releases), or build it yourself with [Rust](https://rustup.rs): `cargo build --release` (the binary is `target/release/everside`).

Then follow the section for your OS. The last step is the same everywhere: `--install` copies the program into place, asks for your Apple ID, password and 2FA code, renews your apps if the phone is in reach, and schedules a check every 30 minutes. Your password goes into the OS keychain.

### Windows

1. **Install Apple's device driver**: [Apple Devices](https://apps.microsoft.com/detail/9np83lwlpz9k) from the Microsoft Store (or iTunes). It runs the Apple Mobile Device Service, which Everside talks to.
2. **Pair and allow Wi-Fi:** plug the iPhone in, unlock it, tap **Trust**. In Apple Devices, select the phone and turn on **Show this iPhone when on Wi-Fi** (iTunes: *Sync with this iPhone over Wi-Fi*), then **Apply**.
3. **Add your apps:** copy your `.ipa` files into `%LOCALAPPDATA%\everside\apps` (create the folder if it isn't there).
4. **Install**, in PowerShell, from the folder you downloaded it to:
   ```powershell
   .\everside-windows-x86_64.exe --install
   ```

### macOS

1. **Pair and allow Wi-Fi:** plug the iPhone in, unlock it, tap **Trust**. In Finder, select the phone, turn on **Show this iPhone when on Wi-Fi**, then **Apply**.
2. **Add your apps:** copy your `.ipa` files into `~/Library/Application Support/everside/apps` (create the folder if it isn't there).
3. **Install**, in Terminal, from the folder you downloaded it to:
   ```sh
   xattr -d com.apple.quarantine everside-macos-* 2>/dev/null   # downloaded binaries only
   chmod +x everside-macos-*
   ./everside-macos-* --install
   ```
   If macOS asks whether `everside` may use the keychain, choose **Always Allow**.

### Linux

1. **Install usbmuxd** (`sudo apt install usbmuxd`, `sudo dnf install usbmuxd`, `sudo pacman -S usbmuxd`), and a Secret Service keyring if your desktop has none (GNOME Keyring and KWallet both work).
2. **Pair and allow Wi-Fi:** plug the iPhone in, unlock it, then:
   ```sh
   uvx pymobiledevice3 lockdown pair                  # tap Trust on the phone
   uvx pymobiledevice3 lockdown wifi-connections on
   ```
3. **Add your apps:** copy (or symlink) your `.ipa` files into `~/.local/state/everside/apps` (create the folder if it isn't there).
4. **Install**, from the folder you downloaded it to:
   ```sh
   chmod +x everside-linux-x86_64
   ./everside-linux-x86_64 --install
   ```
   This uses a systemd user timer. Without systemd, have cron run `~/.local/bin/everside` every 30 minutes.

### Raspberry Pi, or a server without a desktop

Use `everside-linux-arm64` on a 64-bit Raspberry Pi OS. Follow the Linux steps, but install with:

```sh
export EVERSIDE_NTFY=https://ntfy.sh/some-long-random-name   # optional, see below
./everside-linux-arm64 --install --no-keyring
```

- **`--no-keyring`** is for systems with no desktop keyring. It keeps your Apple ID password, certificate and login data **unencrypted** in `~/.local/state/everside/secrets`, which only your user (and root) can open. Anyone who can read the disk or SD card can read them, so consider a separate Apple ID.
- **`EVERSIDE_NTFY`** sends warnings to your phone through the free [ntfy](https://ntfy.sh) app, since there's no desktop to show them on. Subscribe to the same address in the app. Anyone who knows the address can read the warnings, so make it hard to guess. They can include app file names.

### Update or uninstall

**Coming from `ipa-renew`?** That's Everside's old name. Download Everside and run it with `--install`: it brings your login and apps along and switches off the old scheduled job. You can then delete the old `ipa-renew` program. Settings that started with `IPA_` now start with `EVERSIDE_`.

To update, download the new version and run it with `--install` again. It keeps your login and apps.

To stop the renewals:

| OS | Command |
|---|---|
| Windows | `Unregister-ScheduledTask everside` (PowerShell) |
| macOS | `launchctl bootout gui/$(id -u)/everside; rm ~/Library/LaunchAgents/everside.plist` |
| Linux | `systemctl --user disable --now everside.timer` |

Then delete the program (`~/.local/bin/everside`, on Windows it's in the folder below) and [its folder](#usage).

## Usage

```sh
everside --install        # set up or update: copy into place, log in, renew, schedule
everside                  # renew the apps that are due (what the scheduler runs)
everside --force          # renew every app now
everside --login          # save a new Apple ID / password (asks for 2FA), then renew now
everside --host 1.2.3.4   # reach the phone at this address instead of looking for it
everside --help           # also prints where your apps folder is
everside --version        # print the version and exit
```

If your terminal can't find `everside`, use its full path: `~/.local/bin/everside`, or `& "$env:LOCALAPPDATA\everside\everside.exe"` in PowerShell.

To add or update an app, drop its `.ipa` into the apps folder. The next check installs it, or run `everside` to do it now. Removing an `.ipa` stops its renewals but leaves the app on the phone.

| Env var | Purpose |
|---|---|
| `EVERSIDE_UDID` | Pick the phone when several are paired with this computer. Set it before `--install` so scheduled runs use it too (on Windows, set it for your user with `setx`) |
| `EVERSIDE_NTFY` | An [ntfy](https://ntfy.sh) address to send warnings to, as well as the desktop. Set it before `--install`, like `EVERSIDE_UDID` |
| `EVERSIDE_DEBUG=1` | Verbose logs, including every Apple request and the iPhone side's full output |

**Files**, all in one folder per user (`everside --help` shows it):

| OS | Folder |
|---|---|
| Windows | `%LOCALAPPDATA%\everside` |
| macOS | `~/Library/Application Support/everside` |
| Linux | `~/.local/state/everside` (or `$XDG_STATE_HOME/everside`) |

It holds `apps/` (your IPAs), `renew.log` (one timestamped line per attempt), `renewed/` (when each app was last renewed), `last-address` (where the phone was last seen on Wi-Fi), and `apple-id`.

**Warnings:** you get a notification, at most every 12 hours, when an app is a day from expiring or a new one can't be installed. It says why.

**New profile or full install:** if the phone already has the same version, signed with the same certificate, only the new profile is sent. A new or changed `.ipa`, or a new certificate, means a full install.

**When something fails:** if the phone drops off halfway, it reconnects and tries again. Each app is renewed on its own, so one broken app doesn't stop the rest. After a failure it tries again in about 30 minutes, then less and less often, up to every 6 hours. `--force` tries right away.

**Already use iloader?** Everside reads iloader's saved login (with *save credentials* on), device trust and signing certificate, so you can skip `--login`. Both tools share one login and one certificate instead of fighting over them.

## How it finds the phone

1. **usbmuxd**, the system service that talks to iPhones: Apple's on Windows and macOS, the open-source one on Linux. It covers a plugged-in phone. On Windows and macOS it also covers Wi-Fi, once *Show this iPhone when on Wi-Fi* is on.
2. **The last Wi-Fi address it was seen at**, tried directly.
3. **Bonjour** on the local network (`_apple-mobdev2._tcp`, the service iPhones announce for Wi-Fi sync), for up to 15 seconds. This is the main Wi-Fi path on Linux.

A locked iPhone dozes on Wi-Fi and only answers now and then, so a run can miss it. That's fine: the next run is 30 minutes later, and a renewal is only due after 4 days, which leaves 3 days of slack. Once the phone answers, Everside keeps that one connection open while it signs and installs, so the phone is less likely to drop off halfway.

## Your Apple ID and what leaves your computer

- **Your password** is saved in your OS keychain (or, with `--no-keyring`, unencrypted in a private folder) and used only to sign in to Apple.
- **A third-party server helps with the login.** Apple expects sign-ins to carry device-verification codes ("anisette data") that only Apple's own software can make. Everside gets them from `mac-ani.jkcoxson.com`, a server it doesn't control. That server sees your IP address and the identifier and verification data of the made-up "Mac" that Everside signs in as. It is not sent your Apple ID, password or 2FA code.
- **There is no Everside server** and no telemetry. If you'd rather not use your main Apple ID, a separate free one works too.

## Limitations

- **Same network only.** The phone only accepts these connections from the local network. A VPN back home (Tailscale, WireGuard) reaches the phone, but iOS hangs up on the kind of connection Everside uses. The phone has to be home about once every 5 days.
- **You must be logged in to the computer.** The Apple ID password lives in your user keychain, so renewals run while you're logged in (the computer can be locked). `--no-keyring` on Linux removes this limit.
- **Certificates are never revoked automatically.** If Apple says the certificate limit is reached, the run fails instead of revoking one, because revoking would break apps signed with it. Free one up in iloader or on [developer.apple.com](https://developer.apple.com/account/resources/certificates/list).
- **Networks that block device-to-device traffic** (guest Wi-Fi, "AP/client isolation", many campus and hotel networks) hide the phone. Use a cable there.

## Troubleshooting

Check the log first (`renew.log` in the folder above), or run `EVERSIDE_DEBUG=1 everside --force` in a terminal. Don't post debug output publicly: it can contain login tokens.

| Message | Fix |
|---|---|
| `phone not on USB or this Wi-Fi` | Plug it in, or check it's on the same Wi-Fi. Unlocking the phone wakes it up. On Windows/macOS make sure *Show this iPhone when on Wi-Fi* is on |
| `Your account information was entered incorrectly`, or keyring / `NoEntry` errors | Run `everside --login` in a terminal |
| `Apple wants a 2FA code` | Apple stopped trusting this computer: run `everside --force` in a terminal and enter the code |
| `no .ipa files in …` | Put your IPAs in the folder it names |
| `couldn't run uv` | [Install uv](https://docs.astral.sh/uv/getting-started/installation/), and on macOS/Linux run `everside --install` again if it has moved |
| `NotPairedError` / `PairingDialogResponsePending` | Plug the phone in, unlock it, tap **Trust**, and repeat the pairing step for your OS |
| Windows: Bonjour finds nothing | Allow Python through Windows Firewall when prompted, or rely on Apple Devices' Wi-Fi sync (step 2) |

## How it's built

```
src/main.rs        CLI, a renewal from start to finish, per-OS folders, log, notifications
src/install.rs     --install: copy into place, schedule with Task Scheduler / launchd / systemd
src/state.rs       which apps are due, waiting after failures, spacing out warnings
src/sign.rs        Apple ID login (--login, or iloader's saved one) and signing, with isideload
scripts/phone.py   find the phone and install, with pymobiledevice3 (embedded in the binary)
```

- **Signing** is Rust with [isideload](https://github.com/nab138/isideload), the library iloader is built on. It talks to Apple's developer services, handles anisette, and re-signs nested bundles. It reuses iloader's settings exactly, so Apple sees the same trusted "Mac" (no repeated 2FA) and the same certificate.
- **The iPhone side** is [pymobiledevice3](https://github.com/doronz88/pymobiledevice3), which `uv` fetches at a pinned version on first run. Its Wi-Fi connections hold up on current iOS, it finds pair records wherever each OS keeps them, and it answers the phone's heartbeat so a session stays alive. The script is compiled into the binary and written next to your apps on each run.

## Contributing

Bug reports and pull requests are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md). Report security problems [privately](SECURITY.md).

## Credits

[isideload](https://github.com/nab138/isideload) and [iloader](https://github.com/nab138/iloader) by nab138, [pymobiledevice3](https://github.com/doronz88/pymobiledevice3) by doronz88, [idevice](https://github.com/jkcoxson/idevice) by jkcoxson.

## License

MIT, see [LICENSE](LICENSE).
