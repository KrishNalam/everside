# ipa-renew

**Keep your sideloaded iPhone apps from expiring, automatically, whenever your phone is home.**

Apps you sideload with a free Apple ID stop opening after 7 days. `ipa-renew` is a small program that runs in the background on your computer (Windows, macOS or Linux). Every 30 minutes it checks whether your iPhone is plugged in or on the same Wi-Fi. When the last renewal is 4 or more days old, it signs every app again with a fresh 7-day profile and reinstalls it. Your app data is kept. You never have to touch the phone.

There is **nothing to install on the iPhone**: no store app, no VPN, no profile.

```
every 30 min (Task Scheduler / launchd / systemd)
   │
   ▼
ipa-renew ── renewed < 4 days ago? ──► exit
   │
   ├─ find the phone ── USB, or Wi-Fi through usbmuxd (Finder / Apple Devices Wi-Fi sync)
   │                  └─ same Wi-Fi via Bonjour (_apple-mobdev2._tcp), last address first
   │
   ├─ sign ──── your Apple ID, saved once in the OS keychain (isideload)
   │
   └─ install ─ over the same connection, kept open so the phone can't doze off (pymobiledevice3)
```

## Why another one?

Tools for this already exist. Each one gives something up:

| | Auto-renews on home Wi-Fi | Nothing on the phone | Open source | Windows | macOS | Linux |
|---|:-:|:-:|:-:|:-:|:-:|:-:|
| [AltStore](https://altstore.io) + AltServer | ✅ | ❌ needs the AltStore app | ✅ | ✅ | ✅ | ❌ |
| [SideStore](https://sidestore.io) | ✅ (on the phone itself) | ❌ needs SideStore + a VPN app | ✅ | – | – | – |
| [Sideloadly](https://sideloadly.io) daemon | ✅ | ✅ | ❌ | ✅ | ✅ | ❌ |
| [iloader](https://iloader.app) | ❌ (installs by hand) | ✅ | ✅ | ✅ | ✅ | ✅ |
| [Impactor](https://github.com/claration/impactor) | ✅ (USB only on Linux) | ✅ | ✅ | ✅ | ✅ | ✅ |
| **ipa-renew** | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |

The closest is Impactor, a full sideloading app with a GUI. On Linux, though, its auto-refresh needs the phone plugged in; `ipa-renew` renews over Wi-Fi there too. `ipa-renew` does only the renewing. It is a single command-line program with no GUI and no server to keep open: the OS scheduler starts it, it does its check, and it exits.

> **Status:** tested with a real iPhone on Linux. The Windows and macOS builds pass CI but haven't been tried with a real phone yet. If you run one, please [say how it went](../../issues/new/choose).

## What you need

- An iPhone and a computer on the same Wi-Fi (or a cable).
- A free Apple ID. Apple's free-account limits apply: 7-day profiles, **3 sideloaded apps at once** (counting SideStore and the like), and 10 new app IDs a week.
- [uv](https://docs.astral.sh/uv/getting-started/installation/), which installs and runs the iPhone side (pymobiledevice3) for you.
- The `.ipa` files you want to keep alive.

## Install

Download the binary for your computer from [Releases](../../releases), or build it yourself with [Rust](https://rustup.rs): `cargo build --release` (the binary is `target/release/ipa-renew`).

Then follow the section for your OS. Each one does the same four things: pair the phone, allow Wi-Fi, log in to Apple, and schedule the program.

### Windows

1. **Install Apple's device driver**: [Apple Devices](https://apps.microsoft.com/detail/9np83lwlpz9k) from the Microsoft Store (or iTunes). It runs the Apple Mobile Device Service, which `ipa-renew` talks to.
2. **Pair and allow Wi-Fi:** plug the iPhone in, unlock it, tap **Trust**. In Apple Devices, select the phone and turn on **Show this iPhone when on Wi-Fi** (iTunes: *Sync with this iPhone over Wi-Fi*), then **Apply**.
3. **Put the program in place** (PowerShell):
   ```powershell
   mkdir "$env:LOCALAPPDATA\ipa-renew\apps" -Force
   Move-Item ipa-renew-windows-x86_64.exe "$env:LOCALAPPDATA\ipa-renew\ipa-renew.exe"
   ```
   Copy your `.ipa` files into `%LOCALAPPDATA%\ipa-renew\apps`.
4. **Log in once and do the first renewal** (asks for your Apple ID, password and 2FA code):
   ```powershell
   & "$env:LOCALAPPDATA\ipa-renew\ipa-renew.exe" --login
   ```
   The password is kept in Windows Credential Manager.
5. **Schedule it every 30 minutes**, hidden, on battery too:
   ```powershell
   $exe = "$env:LOCALAPPDATA\ipa-renew\ipa-renew.exe"
   Register-ScheduledTask -TaskName ipa-renew `
     -Action (New-ScheduledTaskAction -Execute conhost.exe -Argument "--headless `"$exe`"") `
     -Trigger (New-ScheduledTaskTrigger -Once -At (Get-Date) -RepetitionInterval (New-TimeSpan -Minutes 30)) `
     -Settings (New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable)
   ```

### macOS

1. **Pair and allow Wi-Fi:** plug the iPhone in, unlock it, tap **Trust**. In Finder, select the phone, turn on **Show this iPhone when on Wi-Fi**, then **Apply**.
2. **Put the program in place:**
   ```sh
   mkdir -p ~/.local/bin "$HOME/Library/Application Support/ipa-renew/apps"
   mv ipa-renew-macos-* ~/.local/bin/ipa-renew && chmod +x ~/.local/bin/ipa-renew
   xattr -d com.apple.quarantine ~/.local/bin/ipa-renew 2>/dev/null   # downloaded binaries only
   ```
   Copy your `.ipa` files into `~/Library/Application Support/ipa-renew/apps`.
3. **Log in once and do the first renewal:** `~/.local/bin/ipa-renew --login`. The password is kept in your login Keychain. If macOS asks whether `ipa-renew` may use it, choose **Always Allow**.
4. **Schedule it every 30 minutes** with a launch agent:
   ```sh
   cat > ~/Library/LaunchAgents/ipa-renew.plist <<EOF
   <?xml version="1.0" encoding="UTF-8"?>
   <!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
   <plist version="1.0"><dict>
     <key>Label</key><string>ipa-renew</string>
     <key>ProgramArguments</key><array><string>$HOME/.local/bin/ipa-renew</string></array>
     <key>StartInterval</key><integer>1800</integer>
     <key>RunAtLoad</key><true/>
     <key>EnvironmentVariables</key><dict>
       <key>PATH</key><string>$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin</string>
     </dict>
   </dict></plist>
   EOF
   launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/ipa-renew.plist
   ```

### Linux

1. **Install usbmuxd** (`sudo apt install usbmuxd`, `sudo dnf install usbmuxd`, `sudo pacman -S usbmuxd`), and a Secret Service keyring if your desktop has none (GNOME Keyring and KWallet both work).
2. **Pair and allow Wi-Fi:** plug the iPhone in, unlock it, then:
   ```sh
   uvx pymobiledevice3 lockdown pair                  # tap Trust on the phone
   uvx pymobiledevice3 lockdown wifi-connections on
   ```
3. **Put the program in place:**
   ```sh
   mkdir -p ~/.local/bin ~/.local/state/ipa-renew/apps
   mv ipa-renew-linux-x86_64 ~/.local/bin/ipa-renew && chmod +x ~/.local/bin/ipa-renew
   ```
   Copy (or symlink) your `.ipa` files into `~/.local/state/ipa-renew/apps`.
4. **Log in once and do the first renewal:** `ipa-renew --login`. The password goes into your desktop keyring.
5. **Schedule it every 30 minutes** with a systemd user timer:
   ```sh
   mkdir -p ~/.config/systemd/user
   cat > ~/.config/systemd/user/ipa-renew.service <<'EOF'
   [Unit]
   Description=Renew sideloaded iPhone apps

   [Service]
   Type=oneshot
   ExecStart=%h/.local/bin/ipa-renew
   Environment=PATH=%h/.local/bin:/usr/local/bin:/usr/bin:/bin
   EOF
   cat > ~/.config/systemd/user/ipa-renew.timer <<'EOF'
   [Unit]
   Description=Renew sideloaded iPhone apps every 30 minutes

   [Timer]
   OnStartupSec=2min
   OnUnitActiveSec=30min

   [Install]
   WantedBy=timers.target
   EOF
   systemctl --user enable --now ipa-renew.timer
   ```
   It runs inside your login session, so it can reach the keyring and show notifications.

## Usage

```sh
ipa-renew                  # renew if the last renewal is 4+ days old (what the scheduler runs)
ipa-renew --force          # renew now
ipa-renew --login          # save a new Apple ID / password (asks for 2FA), then renew now
ipa-renew --host 1.2.3.4   # reach the phone at this address instead of looking for it
ipa-renew --help           # also prints where your apps folder is
```

To add or swap an app, drop its `.ipa` into the apps folder and run `ipa-renew --force`.

| Env var | Purpose |
|---|---|
| `IPA_UDID` | Pick the phone when several are paired with this computer |
| `IPA_DEBUG=1` | Verbose logs, including every Apple request and the iPhone side's full output |

**Files**, all in one folder per user (`ipa-renew --help` shows it):

| OS | Folder |
|---|---|
| Windows | `%LOCALAPPDATA%\ipa-renew` |
| macOS | `~/Library/Application Support/ipa-renew` |
| Linux | `~/.local/state/ipa-renew` (or `$XDG_STATE_HOME/ipa-renew`) |

It holds `apps/` (your IPAs), `renew.log` (one timestamped line per attempt), `last-renewed`, `last-address` (where the phone was last seen on Wi-Fi), and `apple-id`.

**Expiry warning:** once the last renewal is 6+ days old, every run shows a desktop notification saying why it couldn't renew.

**Already use iloader?** `ipa-renew` reads iloader's saved login (with *save credentials* on), device trust and signing certificate, so you can skip `--login`. Both tools share one login and one certificate instead of fighting over them.

## How it finds the phone

1. **usbmuxd**, the system service that talks to iPhones: Apple's on Windows and macOS, the open-source one on Linux. It covers a plugged-in phone. On Windows and macOS it also covers Wi-Fi, once *Show this iPhone when on Wi-Fi* is on.
2. **The last Wi-Fi address it was seen at**, tried directly.
3. **Bonjour** on the local network (`_apple-mobdev2._tcp`, the service iPhones announce for Wi-Fi sync), for up to 15 seconds. This is the main Wi-Fi path on Linux.

A locked iPhone dozes on Wi-Fi and only answers now and then, so a run can miss it. That's fine: the next run is 30 minutes later, and a renewal is only due after 4 days, which leaves 3 days of slack. Once the phone answers, `ipa-renew` keeps that one connection open while it signs and installs, so the phone can't drop off halfway.

## Your Apple ID and what leaves your computer

- **Your password** is saved in your OS keychain and used only to sign in to Apple.
- **A third-party server helps with the login.** Apple expects sign-ins to carry device-verification codes ("anisette data") that only Apple's own software can make. `ipa-renew` gets them from `mac-ani.jkcoxson.com`, a server it doesn't control. That server sees your IP address and the identifier and verification data of the made-up "Mac" that `ipa-renew` signs in as. It is not sent your Apple ID, password or 2FA code.
- **There is no `ipa-renew` server** and no telemetry. If you'd rather not use your main Apple ID, a separate free one works too.

## Limitations

- **Same network only.** Apple only accepts these connections from the local network. A VPN back home (Tailscale, WireGuard) reaches the phone, but iOS hangs up as soon as the session starts. The phone has to be home about once every 5 days.
- **You must be logged in to the computer.** The Apple ID password lives in your user keychain, so renewals run while you're logged in (the computer can be locked).
- **Certificates are never revoked automatically.** If Apple says the certificate limit is reached, the run fails instead of revoking one, because revoking would break apps signed with it. Free one up in iloader or on [developer.apple.com](https://developer.apple.com/account/resources/certificates/list).
- **Networks that block device-to-device traffic** (guest Wi-Fi, "AP/client isolation", many campus and hotel networks) hide the phone. Use a cable there.

## Troubleshooting

Check the log first (`renew.log` in the folder above), or run `IPA_DEBUG=1 ipa-renew --force` in a terminal. Don't post debug output publicly: it can contain login tokens.

| Message | Fix |
|---|---|
| `phone not on USB or this Wi-Fi` | Plug it in, or check it's on the same Wi-Fi. Unlocking the phone wakes it up. On Windows/macOS make sure *Show this iPhone when on Wi-Fi* is on |
| `Your account information was entered incorrectly`, or keyring / `NoEntry` errors | Run `ipa-renew --login` in a terminal |
| `Apple wants a 2FA code` | Apple stopped trusting this computer: run `ipa-renew --force` in a terminal and enter the code |
| `no .ipa files in …` | Put your IPAs in the folder it names |
| `couldn't run uv` | [Install uv](https://docs.astral.sh/uv/getting-started/installation/), and on macOS/Linux make sure the scheduler's `PATH` includes it (`~/.local/bin`) |
| `NotPairedError` / `PairingDialogResponsePending` | Plug the phone in, unlock it, tap **Trust**, and repeat the pairing step for your OS |
| Windows: Bonjour finds nothing | Allow Python through Windows Firewall when prompted, or rely on Apple Devices' Wi-Fi sync (step 2) |

## How it's built

```
src/main.rs        CLI, 4-day schedule, per-OS folders, log, expiry notification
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
