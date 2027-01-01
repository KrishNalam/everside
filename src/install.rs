//! `--install`: put this binary in its permanent place and have the OS run it every 30 minutes.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use rootcause::prelude::*;

/// What this program was called up to 0.3.0.
pub const OLD_NAME: &str = "ipa-renew";

/// Copy this binary to `dir`'s OS-specific home, renew once with that copy (logging in first if
/// needed), and schedule it. Nothing is scheduled if that run fails, so a wrong
/// password isn't retried against Apple every 30 minutes. A phone out of reach is not a failure.
pub fn install(dir: &Path, login: bool) -> Result<(), Report> {
    crate::apps(&dir.join("apps")).context("put the .ipa files you want to keep alive in the apps folder first")?;
    if find_uv().is_none() {
        bail!("uv isn't installed: get it from https://docs.astral.sh/uv/, open a new terminal and try again");
    }

    let exe = if cfg!(windows) {
        dir.join("everside.exe")
    } else {
        std::env::home_dir().ok_or_else(|| report!("no home folder"))?.join(".local/bin/everside")
    };
    copy_to(&std::env::current_exe()?, &exe).context(format!("couldn't write {}", exe.display()))?;
    println!("installed {}", exe.display());

    // An earlier failure mustn't make this run wait its turn.
    crate::state::forget_failures(dir);
    // Run the installed copy, not this one: macOS ties "Always Allow" for the keychain to a program.
    let mut first = Command::new(&exe);
    if login || crate::sign::apple_id(dir).is_err() {
        first.arg("--login");
    }
    if !first.status()?.success() {
        bail!("the first run failed, so nothing was scheduled. Fix the problem above, then run --install --login again");
    }

    schedule(&exe)?;
    switch_off_old_job();
    // No desktop means nobody stays logged in, and systemd stops a user's timers when they log out.
    if dir.join("secrets").is_dir() && run(Command::new("loginctl").arg("enable-linger")).is_err() {
        println!("one more step, so it also runs while you're logged out: sudo loginctl enable-linger \"$USER\"");
    }
    println!("scheduled: it now checks every 30 minutes");
    Ok(())
}

/// Replace `to` with `from` in one step. A plain copy would truncate a binary that is running,
/// or itself, when the installed copy is what's running --install.
fn copy_to(from: &Path, to: &Path) -> Result<(), Report> {
    if to.canonicalize().is_ok_and(|t| from.canonicalize().is_ok_and(|f| f == t)) {
        return Ok(());
    }
    std::fs::create_dir_all(to.parent().unwrap())?;
    let new = to.with_extension("new");
    std::fs::copy(from, &new)?;
    std::fs::rename(&new, to)?;
    Ok(())
}

/// The folder on PATH that holds uv.
fn find_uv() -> Option<PathBuf> {
    let name = if cfg!(windows) { "uv.exe" } else { "uv" };
    std::env::split_paths(&std::env::var_os("PATH")?).find(|d| d.is_absolute() && d.join(name).is_file())
}

/// What the scheduled run needs from this terminal's environment: launchd and systemd don't read
/// the shell's startup files.
fn env() -> Vec<(&'static str, String)> {
    let uv = find_uv().map(|d| format!("{}:", d.display())).unwrap_or_default();
    let mut env = vec![("PATH", format!("{uv}/usr/local/bin:/usr/bin:/bin"))];
    for key in ["EVERSIDE_UDID", "EVERSIDE_NTFY", "XDG_STATE_HOME", "XDG_DATA_HOME"] {
        env.extend(std::env::var(key).ok().filter(|v| !v.is_empty()).map(|v| (key, v)));
    }
    env
}

fn schedule(exe: &Path) -> Result<(), Report> {
    if cfg!(windows) {
        // Tasks get the user's own environment, so there is no PATH to pass on.
        run(Command::new("powershell").args(["-NoProfile", "-Command", WINDOWS_TASK]).env("EVERSIDE_EXE", exe))
    } else if cfg!(target_os = "macos") {
        let home = std::env::home_dir().ok_or_else(|| report!("no home folder"))?;
        let agents = home.join("Library/LaunchAgents");
        std::fs::create_dir_all(&agents)?;
        let plist = agents.join("everside.plist");
        std::fs::write(&plist, launch_agent(exe, &env()))?;
        let uid = Command::new("id").arg("-u").output()?.stdout;
        let gui = format!("gui/{}", String::from_utf8_lossy(&uid).trim());
        // Unload an earlier install; fails harmlessly when there is none.
        Command::new("launchctl").args(["bootout", &format!("{gui}/everside")]).output().ok();
        run(Command::new("launchctl").arg("bootstrap").arg(gui).arg(plist))
    } else {
        let config = match std::env::var_os("XDG_CONFIG_HOME") {
            Some(v) => PathBuf::from(v),
            None => std::env::home_dir().ok_or_else(|| report!("no home folder"))?.join(".config"),
        };
        let units = config.join("systemd/user");
        std::fs::create_dir_all(&units)?;
        std::fs::write(units.join("everside.service"), systemd_service(exe, &env()))?;
        std::fs::write(units.join("everside.timer"), SYSTEMD_TIMER)?;
        run(Command::new("systemctl").args(["--user", "daemon-reload"]))
            .context("no systemd here? Have cron run everside every 30 minutes instead")?;
        run(Command::new("systemctl").args(["--user", "enable", "--now", "everside.timer"]))
    }
}

/// Keep the job `ipa-renew --install` set up from running beside this one. Best effort: usually
/// there is none, and then these fail harmlessly.
fn switch_off_old_job() {
    let quiet = |program: &str, args: &[&str]| Command::new(program).args(args).output().ok();
    if cfg!(windows) {
        quiet("powershell", &["-NoProfile", "-Command", &format!("Disable-ScheduledTask {OLD_NAME}")]);
    } else if cfg!(target_os = "macos") {
        let uid = quiet("id", &["-u"]).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned());
        let job = format!("gui/{}/{OLD_NAME}", uid.unwrap_or_default());
        quiet("launchctl", &["disable", &job]);
        quiet("launchctl", &["bootout", &job]);
    } else {
        quiet("systemctl", &["--user", "disable", "--now", &format!("{OLD_NAME}.timer")]);
    }
}

fn run(cmd: &mut Command) -> Result<(), Report> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    let out = cmd.output().context(format!("couldn't run {name}"))?;
    if !out.status.success() {
        bail!("{name} failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

// conhost --headless: no console window flashing up every 30 minutes.
const WINDOWS_TASK: &str = "\
$ErrorActionPreference = 'Stop'
$a = New-ScheduledTaskAction -Execute conhost.exe -Argument ('--headless \"' + $env:EVERSIDE_EXE + '\"')
$t = New-ScheduledTaskTrigger -Once -At (Get-Date) -RepetitionInterval (New-TimeSpan -Minutes 30)
$s = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable
Register-ScheduledTask -TaskName everside -Action $a -Trigger $t -Settings $s -Force | Out-Null";

const SYSTEMD_TIMER: &str = "\
[Unit]
Description=Renew sideloaded iPhone apps every 30 minutes

[Timer]
OnStartupSec=2min
OnUnitActiveSec=30min

[Install]
WantedBy=timers.target
";

fn systemd_service(exe: &Path, env: &[(&str, String)]) -> String {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%");
    let env: String = env.iter().map(|(k, v)| format!("Environment=\"{k}={}\"\n", esc(v))).collect();
    let exe = esc(&exe.to_string_lossy()).replace('$', "$$");
    format!("[Unit]\nDescription=Renew sideloaded iPhone apps\n\n[Service]\nType=oneshot\nExecStart=\"{exe}\"\n{env}")
}

fn launch_agent(exe: &Path, env: &[(&str, String)]) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let env: String = env.iter().map(|(k, v)| format!("    <key>{k}</key><string>{}</string>\n", esc(v))).collect();
    let exe = esc(&exe.to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>everside</string>
  <key>ProgramArguments</key><array><string>{exe}</string></array>
  <key>StartInterval</key><integer>1800</integer>
  <key>RunAtLoad</key><true/>
  <key>EnvironmentVariables</key><dict>
{env}  </dict>
</dict></plist>
"#
    )
}

#[test]
fn escapes_odd_paths() {
    let env = [("PATH", "/a%b:/c\"d&e".to_owned())];
    let unit = systemd_service(Path::new("/home/a $b/everside"), &env);
    assert!(unit.contains("ExecStart=\"/home/a $$b/everside\"\n"), "{unit}");
    assert!(unit.contains("Environment=\"PATH=/a%%b:/c\\\"d&e\"\n"), "{unit}");
    let plist = launch_agent(Path::new("/Users/a&b/everside"), &env);
    assert!(plist.contains("<string>/Users/a&amp;b/everside</string>"), "{plist}");
}

#[test]
fn copy_replaces_but_never_truncates_itself() {
    let dir = std::env::temp_dir().join(format!("everside-test-{}", std::process::id()));
    let (from, to) = (dir.join("from"), dir.join("bin/to"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&from, "new").unwrap();
    copy_to(&from, &to).unwrap();
    copy_to(&from, &to).unwrap();
    copy_to(&to, &to).unwrap();
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "new");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// CI only: registers a real job for $EVERSIDE_TEST_EXE; the workflow then waits for it to run.
#[test]
#[ignore = "changes this computer's scheduled jobs"]
fn schedules_for_real() {
    let exe = PathBuf::from(std::env::var("EVERSIDE_TEST_EXE").unwrap());
    schedule(&exe).unwrap();
    schedule(&exe).unwrap(); // installing again must work too
}
