use std::path::PathBuf;
use std::process::Command;

#[test]
fn version_flag_prints_package_version_and_exits() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(format!("version-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_ipa-renew"))
        .arg("--version")
        .env("HOME", &dir)
        .env("XDG_STATE_HOME", dir.join("state"))
        .env("LOCALAPPDATA", &dir)
        .env("PATH", "")
        .output()
        .unwrap();

    let entries: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        output.status.success(),
        "expected exit 0, got {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("ipa-renew {}\n", env!("CARGO_PKG_VERSION"))
    );
    assert!(entries.is_empty(), "--version created files in its home dir");
}
