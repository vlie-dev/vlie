// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use super::*;

/// The retry without native plugins runs the same configuration again,
/// so it writes the same generator warnings: each is reported once.
#[cfg(unix)]
#[test]
fn the_native_codegen_retry_reports_a_generator_warning_once() {
    let tmp = tempfile::tempdir().unwrap();
    let gradle = tmp.path().join("gradle");
    vlie_test_support::write_executable(
        &gradle,
        "#!/bin/sh\n\
         echo 'vlie-generator-warning: source generator :bad cannot be created' >&2\n\
         case \"$*\" in *vlieSkipNativeCodegen*) exit 0 ;; esac\n\
         echo 'vlie-native-codegen: :generateProto grpc' >&2\n\
         exit 1\n",
    )
    .unwrap();
    let warnings = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
    let sink = std::sync::Arc::clone(&warnings);
    let options = SyncOptions::new(tmp.path().to_path_buf()).with_progress(move |line| {
        sink.lock().push(line.to_owned());
    });
    let mut args = vec![PathBuf::from("vlieProjectModel")];
    let mut gen_state = GenerationState::default();
    for _ in 0..2 {
        run_generation(
            &gradle,
            &mut args,
            tmp.path(),
            "",
            &isolated_options(tmp.path(), &options),
            &mut gen_state,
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
