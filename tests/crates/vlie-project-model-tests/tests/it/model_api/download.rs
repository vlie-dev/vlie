// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_project_model::download::{DownloadFailure, DownloadFailureKind, listed};

#[test]
fn download_remedies_follow_failure_kind_and_offline_state() {
    use DownloadFailureKind::*;
    for (kind, online, offline) in [
        (
            Proxy,
            "check the proxy settings",
            "check the proxy settings",
        ),
        (
            Credentials,
            "credentials were refused",
            "credentials were refused",
        ),
        (
            Certificate,
            "certificate isn't trusted",
            "certificate isn't trusted",
        ),
        (NotFound, "artifact was not found", "artifact was not found"),
        (Unreachable, "vlie sync --offline", "build the project once"),
        (
            Offline,
            "turn the build tool's offline mode off",
            "build the project once online",
        ),
    ] {
        for (is_offline, remedy) in [(false, online), (true, offline)] {
            let failure = DownloadFailure {
                kind,
                host: Some("artifacts.example".into()),
                settings: Some("local-settings.xml".into()),
                detail: "reported detail".into(),
                offline: is_offline,
            };
            let text = failure.to_string();
            for expected in [
                "artifacts.example",
                "local-settings.xml",
                remedy,
                "reported detail",
            ] {
                assert!(text.contains(expected), "{text}");
            }
            if is_offline {
                assert!(!text.contains("vlie sync --offline"));
            }
            assert_eq!(
                serde_json::from_str::<DownloadFailure>(&serde_json::to_string(&failure).unwrap())
                    .unwrap(),
                failure
            );
        }
    }
}

#[test]
fn download_remedies_fall_back_to_generic_host_and_settings() {
    let failure = DownloadFailure {
        kind: DownloadFailureKind::Proxy,
        host: None,
        settings: None,
        detail: "refused".into(),
        offline: false,
    };
    assert_eq!(
        failure.to_string(),
        "download from the repository failed at the proxy; check the proxy settings in the build tool's settings: refused"
    );
    let second = DownloadFailure {
        detail: "unreachable".into(),
        ..failure.clone()
    };
    assert_eq!(
        listed(&[failure.clone(), second.clone()]),
        format!("{failure}\n{second}")
    );
    assert_eq!(listed(&[]), "");
}
