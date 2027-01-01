// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_binary_archives::jdk::java_home_macos_at;

#[test]
fn java_home_macos_at_reads_runner_output() {
    struct FakeRunner(vlie_core::ProcessOutput);
    impl vlie_core::ProcessRunner for FakeRunner {
        fn output(
            &self,
            _request: &vlie_core::ProcessRequest,
        ) -> std::io::Result<vlie_core::ProcessOutput> {
            Ok(self.0.clone())
        }
    }
    let ok_runner = FakeRunner(vlie_core::ProcessOutput {
        success: true,
        code: Some(0),
        stdout: b"/Library/Java/JavaVirtualMachines/jdk-21.jdk/Contents/Home\n".to_vec(),
        stderr: Vec::new(),
    });
    assert_eq!(
        java_home_macos_at(Path::new("/usr/libexec/java_home"), &ok_runner),
        Some(PathBuf::from(
            "/Library/Java/JavaVirtualMachines/jdk-21.jdk/Contents/Home"
        ))
    );
    let fail_runner = FakeRunner(vlie_core::ProcessOutput {
        success: false,
        code: Some(1),
        stdout: b"/ignored\n".to_vec(),
        stderr: Vec::new(),
    });
    assert_eq!(
        java_home_macos_at(Path::new("/usr/libexec/java_home"), &fail_runner),
        None
    );
}
