//! The player on a computer with nothing to play through, which a test can
//! make of any Linux one: ALSA knows no device but those its configuration
//! names.
#![cfg(target_os = "linux")]

use std::process::Command;

#[test]
fn it_says_it_has_no_speakers_and_stops() {
    let ran = Command::new(env!("CARGO_BIN_EXE_pixtuoid-lofi-play"))
        // "The global configuration files are specified in the environment
        // variable" (https://github.com/alsa-project/alsa-lib/blob/v1.2.16.1/src/conf.c#L3944-L3946)
        .env("ALSA_CONFIG_PATH", "/dev/null")
        .output()
        .expect("the player starts");
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(
        said.contains("couldn't open any speakers or headphones"),
        "{said}"
    );
    assert!(!ran.status.success());
    assert!(ran.stdout.is_empty(), "it says it plays");
}
