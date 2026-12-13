#![expect(
    clippy::panic_in_result_fn,
    reason = "Test assertions report differences while setup errors propagate"
)]

use std::error::Error;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

#[test]
fn cases_match_expected_output() -> Result<(), Box<dyn Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases");
    let cache = std::env::temp_dir().join(format!("chyron-test-{}", std::process::id()));
    let mut cases = std::fs::read_dir(&root)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    cases.sort();
    for case in cases {
        let config = case.join("config.toml");
        let mut command = Command::new(env!("CARGO_BIN_EXE_chyron"));
        command
            .env_clear()
            .env("TZ", "UTC")
            .env("HOME", &cache)
            .env("XDG_CACHE_HOME", &cache)
            .env(
                "CHYRON_CONFIG",
                if config.exists() {
                    config
                } else {
                    case.join("absent.toml")
                },
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let environment = std::fs::read_to_string(case.join("env")).unwrap_or_default();
        for (key, value) in environment.lines().filter_map(|line| line.split_once('=')) {
            command.env(key, value);
        }
        let mut child = command.spawn()?;
        child
            .stdin
            .take()
            .ok_or("the child has no stdin")?
            .write_all(&std::fs::read(case.join("input.json"))?)?;
        let output = child.wait_with_output()?;
        let expected = std::fs::read_to_string(case.join("expected.txt"))?;
        assert_eq!(
            String::from_utf8(output.stdout)?,
            expected,
            "case {}",
            case.display()
        );
    }
    let _ = std::fs::remove_dir_all(&cache);
    Ok(())
}
