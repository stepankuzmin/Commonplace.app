//! The app is signed so that no other program can put its code into it.

use std::{path::Path, process::Command};

#[test]
fn the_app_has_the_hardened_runtime_and_only_the_right_that_javascript_needs() {
    let folder = std::env::temp_dir().join(commonplace::book::ids::uuid());
    let app = folder.join("Commonplace.app");
    std::fs::create_dir(&folder).unwrap();
    // Any program will do. A copy of the app itself would take seconds to sign.
    let bundle = Command::new("scripts/bundle.sh").arg("/usr/bin/true").arg(&app).arg("test.commonplace").current_dir(Path::new(env!("CARGO_MANIFEST_DIR"))).status().unwrap();
    assert!(bundle.success());
    let signature = Command::new("codesign").args(["--display", "--verbose", "--entitlements", "-", "--xml"]).arg(&app).output().unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    let (details, rights) = (String::from_utf8_lossy(&signature.stderr), String::from_utf8_lossy(&signature.stdout));
    assert!(details.contains("runtime"), "{details}");
    assert_eq!(rights.matches("<key>").count(), 1, "{rights}");
    assert!(rights.contains("<key>com.apple.security.cs.allow-jit</key><true/>"), "{rights}");
}
