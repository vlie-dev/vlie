// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use super::*;

/// The retry without native plugins runs the same configuration again,
/// so it writes the same generator warnings: each is reported once.
#[test]
fn the_native_codegen_retry_reports_a_generator_warning_once() {
    use vlie_core::ProcessOutput;
    use vlie_test_mocks::MockProcessRunner;

    let root = Path::new("workspace");
    let gradle = Path::new("gradle");
    let runner = MockProcessRunner::new();
    runner.script_with(gradle, |request| {
        let retry = request
            .args
            .iter()
            .any(|arg| arg == "-PvlieSkipNativeCodegen=true");
        let mut stderr =
            b"vlie-generator-warning: source generator :bad cannot be created\n".to_vec();
        if !retry {
            stderr.extend_from_slice(b"vlie-native-codegen: :generateProto grpc\n");
        }
        Ok(ProcessOutput {
            success: retry,
            code: Some(if retry { 0 } else { 1 }),
            stdout: Vec::new(),
            stderr,
        })
    });
    let warnings = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
    let sink = std::sync::Arc::clone(&warnings);
    let options = SyncOptions::new(root.to_path_buf()).with_progress(move |line| {
        sink.lock().push(line.to_owned());
    });
    let mut args = vec![PathBuf::from("vlieProjectModel")];
    let mut gen_state = GenerationState::default();
    for _ in 0..2 {
        run_generation(
            gradle,
            &mut args,
            root,
            "",
            &options,
            &mut gen_state,
            &runner,
        )
        .unwrap();
    }
    let warnings = warnings.lock();
    let generator = warnings.iter().filter(|w| w.contains(":bad")).count();
    assert_eq!(generator, 1, "{warnings:?}");
    assert!(gen_state.outcome.failed_modules.contains(&":".to_owned()));
    assert!(
        gen_state
            .outcome
            .failed_compilations
            .contains(&(":".to_owned(), "main".to_owned())),
        "missing protoc plugin retry must keep the affected compilation marked incomplete: {:?}",
        gen_state.outcome
    );
}
