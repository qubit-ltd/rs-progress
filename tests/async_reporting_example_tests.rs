// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
use std::process::Command;

#[test]
fn test_async_reporting_example_runs_complete_demo() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let build = Command::new("cargo")
        .args(["build", "--locked", "--example", "async_reporting"])
        .current_dir(manifest_dir)
        .status()
        .expect("cargo must build the async_reporting example");
    assert!(build.success(), "cargo build must compile the example");

    let target_dir = std::env::var_os("CARGO_TARGET_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| manifest_dir.join("target"));
    let executable_name = format!("async_reporting{}", std::env::consts::EXE_SUFFIX);
    let executable = target_dir.join("debug").join("examples").join(executable_name);
    assert!(executable.is_file(), "cargo must create {}", executable.display());

    let output = Command::new(executable)
        .output()
        .expect("async_reporting example must execute");
    assert!(
        output.status.success(),
        "example failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).expect("example output must be UTF-8"),
        "success: Started -> Running -> Succeeded; work error: Started -> Failed\n"
    );
}
