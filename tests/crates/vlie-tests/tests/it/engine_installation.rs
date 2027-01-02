// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use vlie::engine::{Broken, check_build};

#[test]
fn broken_display_formats_every_variant_with_installation_guidance() {
    let unlocated = Broken::Unlocated(std::io::Error::other("exe vanished")).to_string();
    assert!(
        unlocated.contains("cannot locate the vlie executable"),
        "{unlocated}"
    );
    assert!(unlocated.contains("exe vanished"), "{unlocated}");

    let missing = Broken::Missing(PathBuf::from("/opt/vlied")).to_string();
    assert!(
        missing.contains("the engine is missing at /opt/vlied"),
        "{missing}"
    );

    let unrunnable = Broken::Unrunnable(
        PathBuf::from("/opt/vlied"),
        std::io::Error::other("permission denied"),
    )
    .to_string();
    assert!(
        unrunnable.contains("cannot run the engine at /opt/vlied"),
        "{unrunnable}"
    );
    assert!(unrunnable.contains("permission denied"), "{unrunnable}");

    let mismatched =
        Broken::Mismatched(PathBuf::from("/opt/vlied"), "0.0.0+other".to_owned()).to_string();
    assert!(mismatched.contains("/opt/vlied"), "{mismatched}");
    assert!(mismatched.contains("0.0.0+other"), "{mismatched}");
    assert!(mismatched.contains(vlie::BUILD_ID), "{mismatched}");
}

#[cfg(unix)]
#[test]
fn check_build_reports_missing_unrunnable_empty_mismatched_and_matching_engines() {
    let dir = tempfile::tempdir().unwrap();
    let absent = dir.path().join("no-such-vlied");
    assert!(matches!(check_build(&absent), Err(Broken::Missing(_))));

    // Executing a directory fails with permission/access error -> Unrunnable.
    assert!(matches!(
        check_build(dir.path()),
        Err(Broken::Unrunnable(_, _))
    ));

    let write_script = |name: &str, body: &str| {
        let path = dir.path().join(name);
        vlie_test_support::write_executable(&path, body).unwrap();
        path
    };

    let empty = write_script("empty-vlied", "#!/bin/sh\nexit 1\n");
    let err = check_build(&empty).expect_err("empty output must fail");
    assert!(err.to_string().contains("it reported no build"), "{err}");

    let wrong = write_script("wrong-vlied", "#!/bin/sh\necho '0.0.0+wrong'\n");
    assert!(matches!(
        check_build(&wrong),
        Err(Broken::Mismatched(_, ref theirs)) if theirs == "0.0.0+wrong"
    ));

    let good = write_script(
        "good-vlied",
        &format!("#!/bin/sh\nprintf '%s\\n' '{}'\n", vlie::BUILD_ID),
    );
    assert!(check_build(&good).is_ok());
}

#[test]
fn build_probe_classifies_report_and_launch_failure() {
    use std::io;
    use std::path::Path;
    use vlie::engine::{EngineInspection, Probe, ProbeOutput};

    let engine = Path::new("vlied");
    let missing = EngineInspection::new(engine, |_: &Path, _: Probe| {
        Err(io::Error::from(io::ErrorKind::NotFound))
    });
    assert!(matches!(missing.check_build(), Err(Broken::Missing(path)) if path == engine));
    let unrunnable = EngineInspection::new(engine, |_: &Path, _: Probe| {
        Err(io::Error::from(io::ErrorKind::PermissionDenied))
    });
    assert!(
        matches!(unrunnable.check_build(), Err(Broken::Unrunnable(path, error)) if path == engine && error.kind() == io::ErrorKind::PermissionDenied)
    );

    let verify = |success, output: &[u8]| {
        EngineInspection::new(engine, |path: &Path, arg: Probe| {
            assert_eq!(path, engine);
            assert_eq!(arg, Probe::BuildId);
            Ok(ProbeOutput {
                success,
                stdout: output.to_vec(),
                status: "test outcome".to_owned(),
            })
        })
        .check_build()
    };
    assert!(verify(true, format!(" {}\n", vlie::BUILD_ID).as_bytes()).is_ok());
    assert!(matches!(verify(true, b"old"), Err(Broken::Mismatched(_, build)) if build == "old"));
    assert!(matches!(
        verify(true, b" \n"),
        Err(Broken::Unrunnable(_, _))
    ));
    assert!(matches!(
        verify(false, vlie::BUILD_ID.as_bytes()),
        Err(Broken::Unrunnable(_, _))
    ));
    assert!(matches!(verify(false, b""), Err(Broken::Unrunnable(_, _))));
}

#[test]
fn editor_probe_requires_matching_build_protocol_and_all_feature_arrays() {
    use serde_json::{Value, json};
    use std::path::Path;
    use vlie::engine::{EngineInspection, Probe, ProbeOutput};

    let keys = [
        "requests",
        "serverRequests",
        "notifications",
        "commands",
        "settings",
        "initializationOptions",
        "uriSchemes",
    ];
    let mut features = json!({"protocol":1});
    for key in keys {
        features[key] = json!(["test"]);
    }
    let valid = json!({"build_id":vlie::BUILD_ID,"editor_protocol":1,"editor_features":features});
    let inspect = |success, bytes: &[u8]| {
        EngineInspection::new(Path::new("vlied"), |path: &Path, arg: Probe| {
            assert_eq!(path, Path::new("vlied"));
            assert_eq!(arg, Probe::EditorProtocol);
            Ok(ProbeOutput {
                success,
                stdout: bytes.to_vec(),
                status: "test outcome".to_owned(),
            })
        })
        .editor_protocol()
    };
    let check = |payload: &Value| inspect(true, &serde_json::to_vec(payload).unwrap());
    assert_eq!(check(&valid), Some(features));
    assert!(inspect(false, &serde_json::to_vec(&valid).unwrap()).is_none());
    assert!(inspect(true, b"not JSON").is_none());
    for (field, invalid) in [
        ("build_id", json!("other")),
        ("editor_protocol", json!(2)),
        ("editor_features", json!(null)),
    ] {
        let mut payload = valid.clone();
        payload[field] = invalid;
        assert!(check(&payload).is_none(), "{field}");
    }
    for protocol in [
        json!(0),
        json!(-1),
        json!(1.5),
        json!("1"),
        json!(u64::from(u32::MAX) + 1),
    ] {
        let mut payload = valid.clone();
        payload["editor_protocol"] = protocol.clone();
        payload["editor_features"]["protocol"] = protocol;
        assert!(check(&payload).is_none());
    }
    for key in keys {
        for invalid in [json!(null), json!({}), json!([""]), json!([42])] {
            let mut payload = valid.clone();
            payload["editor_features"][key] = invalid;
            assert!(check(&payload).is_none(), "{key}");
        }
        let mut payload = valid.clone();
        payload["editor_features"]
            .as_object_mut()
            .unwrap()
            .remove(key);
        assert!(check(&payload).is_none(), "{key}");
    }
    let mut boundary = valid;
    boundary["editor_protocol"] = json!(u32::MAX);
    boundary["editor_features"]["protocol"] = json!(u32::MAX);
    boundary["editor_features"]["requests"] = json!([]);
    assert!(check(&boundary).is_some());
}
