// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_sync_core::{SyncError, flight::tells_of_build_files};

    /// REQ-0678: installing a missing tool changes no build file, so its
    /// absence isn't recorded as a failure of them.
    #[test]
    fn only_a_failure_of_the_build_is_recorded() {
        for err in [
            SyncError::Untrusted {
                build_tool: "Maven",
            },
            SyncError::Cancelled,
            SyncError::NoBuild,
            SyncError::NoGradle,
            SyncError::NoMaven,
            SyncError::NoBazel,
            SyncError::NoJvm,
            SyncError::BuildFilesChanged,
            SyncError::IoError(std::io::ErrorKind::PermissionDenied.into()),
            SyncError::WriteError("write failed".into()),
            SyncError::RunUnrecorded(std::io::ErrorKind::PermissionDenied.into()),
            SyncError::FailureUnrecorded {
                failure: "failed".into(),
                record_error: std::io::ErrorKind::PermissionDenied.into(),
            },
            SyncError::WrapperNotExecutable {
                path: "gradlew".into(),
                reason: std::io::ErrorKind::PermissionDenied.into(),
            },
        ] {
            assert!(!tells_of_build_files(&err), "{err:?}");
        }
        assert!(tells_of_build_files(&SyncError::GradleFailed("x".into())));
        assert!(tells_of_build_files(&SyncError::ParseError("x".into())));
    }
}
