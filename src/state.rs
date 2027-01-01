//! What earlier runs left in the state folder: when each app was renewed, failures, and notices.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Renewing more often than this is pointless; the scheduler calls us every 30 minutes.
const MIN_AGE: Duration = Duration::from_secs(4 * 24 * 3600);
/// Free signing lasts 7 days; warn a day before.
const WARN_AGE: Duration = Duration::from_secs(6 * 24 * 3600);
/// The wait after a failed renewal doubles each time, so a wrong password or an Apple outage isn't
/// hammered. Just under the scheduler's 30 minutes, so the first retry is the next run.
const FIRST_WAIT: Duration = Duration::from_secs(25 * 60);
const MAX_WAIT: Duration = Duration::from_secs(6 * 3600);
const NOTICE_GAP: Duration = Duration::from_secs(12 * 3600);
/// A file changed this recently may still be being copied into the folder.
const SETTLE: Duration = Duration::from_secs(60);

fn age_of(file: &Path) -> Option<Duration> {
    fs::metadata(file).and_then(|m| m.modified()).ok()?.elapsed().ok()
}

fn stamp(dir: &Path, ipa: &Path) -> PathBuf {
    dir.join("renewed").join(ipa.file_name().unwrap_or_default())
}

/// Changes when the .ipa is replaced by another version, even under the same name.
fn fingerprint(ipa: &Path) -> String {
    let Ok(m) = fs::metadata(ipa) else { return String::new() };
    let modified = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).unwrap_or_default();
    format!("{} {}", m.len(), modified.as_millis())
}

/// What phone.py said about the certificate this exact file was last installed with; None if it
/// never was installed.
pub fn certs(dir: &Path, ipa: &Path) -> Option<String> {
    let text = fs::read_to_string(stamp(dir, ipa)).ok()?;
    let (file, certs) = text.split_once('\n')?;
    (file == fingerprint(ipa)).then(|| certs.to_owned())
}

/// How long ago this exact file was put on the phone; None if it never was.
pub fn age(dir: &Path, ipa: &Path) -> Option<Duration> {
    certs(dir, ipa)?;
    age_of(&stamp(dir, ipa))
}

pub fn due(dir: &Path, ipa: &Path) -> bool {
    match age(dir, ipa) {
        Some(age) => age >= MIN_AGE,
        None => age_of(ipa).is_none_or(|a| a >= SETTLE),
    }
}

pub fn renewed(dir: &Path, ipa: &Path, certs: &str) -> std::io::Result<()> {
    fs::create_dir_all(dir.join("renewed"))?;
    fs::write(stamp(dir, ipa), format!("{}\n{certs}", fingerprint(ipa)))
}

/// Up to 0.3.0 there was one stamp for all apps. Hand its time on to each app it covered.
pub fn adopt_old_stamp(dir: &Path, apps: &[PathBuf]) -> std::io::Result<()> {
    let old = dir.join("last-renewed");
    let Ok(when) = fs::metadata(&old).and_then(|m| m.modified()) else { return Ok(()) };
    for ipa in apps {
        if age(dir, ipa).is_none() && fs::metadata(ipa)?.modified()? <= when {
            renewed(dir, ipa, "")?;
            fs::File::options().write(true).open(stamp(dir, ipa))?.set_modified(when)?;
        }
    }
    fs::remove_file(old)
}

/// Remember a failed renewal: how many in a row, and why.
pub fn failed(dir: &Path, why: &str) -> std::io::Result<()> {
    let count = last_failure(dir).map_or(1, |(n, _)| n.saturating_add(1));
    fs::write(dir.join("retry"), format!("{count}\n{why}"))
}

fn last_failure(dir: &Path) -> Option<(u32, String)> {
    let text = fs::read_to_string(dir.join("retry")).ok()?;
    let (count, why) = text.split_once('\n')?;
    Some((count.parse().ok()?, why.to_owned()))
}

/// How much longer to leave Apple alone after failures, and the last one's reason.
pub fn waiting(dir: &Path) -> Option<(Duration, String)> {
    let (count, why) = last_failure(dir)?;
    let left = wait(count).checked_sub(age_of(&dir.join("retry"))?)?;
    Some((left, why))
}

fn wait(failures: u32) -> Duration {
    FIRST_WAIT.saturating_mul(1 << failures.saturating_sub(1).min(10)).min(MAX_WAIT)
}

pub fn forget_failures(dir: &Path) {
    fs::remove_file(dir.join("retry")).ok();
    fs::remove_file(dir.join("last-notice")).ok();
}

/// Whether to notify now, given each app's age: one is about to expire, or a new one can't get
/// onto the phone. At most every 12 hours.
pub fn should_notify(dir: &Path, ages: &[Option<Duration>], failed: bool) -> bool {
    let trouble = ages.iter().flatten().any(|a| *a >= WARN_AGE) || failed && (ages.is_empty() || ages.contains(&None));
    if !trouble || age_of(&dir.join("last-notice")).is_some_and(|a| a < NOTICE_GAP) {
        return false;
    }
    fs::write(dir.join("last-notice"), format!("{:?}\n", SystemTime::now())).ok();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Duration = Duration::from_secs(24 * 3600);

    fn folder(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("ipa-renew-{name}-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        fs::create_dir_all(&dir).unwrap();
        let ipa = dir.join("a.ipa");
        fs::write(&ipa, "one").unwrap();
        (dir, ipa)
    }

    fn backdate(file: &Path, by: Duration) {
        fs::File::options().write(true).open(file).unwrap().set_modified(SystemTime::now() - by).unwrap();
    }

    #[test]
    fn each_app_is_due_on_its_own_and_again_when_replaced() {
        let (dir, ipa) = folder("due");
        assert!(!due(&dir, &ipa), "may still be copying");
        backdate(&ipa, DAY);
        assert!(due(&dir, &ipa), "new app");
        renewed(&dir, &ipa, "c1").unwrap();
        assert!(!due(&dir, &ipa) && certs(&dir, &ipa).unwrap() == "c1");
        backdate(&stamp(&dir, &ipa), 5 * DAY);
        assert!(due(&dir, &ipa), "old enough");
        renewed(&dir, &ipa, "c1").unwrap();
        fs::write(&ipa, "version two").unwrap();
        backdate(&ipa, 9 * DAY);
        assert!(due(&dir, &ipa), "replaced by a file with an old date");
        assert!(certs(&dir, &ipa).is_none(), "a new version needs a full install");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn old_stamp_covers_only_apps_it_renewed() {
        let (dir, old) = folder("adopt");
        let new = dir.join("b.ipa");
        fs::write(&new, "new").unwrap();
        fs::write(dir.join("last-renewed"), "").unwrap();
        backdate(&dir.join("last-renewed"), 2 * DAY);
        backdate(&old, 3 * DAY);
        adopt_old_stamp(&dir, &[old.clone(), new.clone()]).unwrap();
        assert_eq!(age(&dir, &old).unwrap().as_secs() / 86400, 2);
        assert!(age(&dir, &new).is_none() && !dir.join("last-renewed").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failures_back_off_and_notices_are_spaced() {
        let (dir, _) = folder("retry");
        assert!(waiting(&dir).is_none());
        failed(&dir, "no\nluck").unwrap();
        failed(&dir, "no\nluck").unwrap();
        let (left, why) = waiting(&dir).unwrap();
        assert!(left > FIRST_WAIT && left <= 2 * FIRST_WAIT && why == "no\nluck");
        backdate(&dir.join("retry"), 2 * FIRST_WAIT);
        assert!(waiting(&dir).is_none());
        assert_eq!(wait(u32::MAX), MAX_WAIT);

        assert!(!should_notify(&dir, &[Some(DAY)], true), "a retry will do");
        assert!(should_notify(&dir, &[Some(DAY), None], true));
        assert!(!should_notify(&dir, &[Some(6 * DAY)], false), "just notified");
        forget_failures(&dir);
        assert!(should_notify(&dir, &[Some(6 * DAY)], false));
        fs::remove_dir_all(dir).unwrap();
    }
}
