// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use vlie_lsp_protocol::protocol::initialization::Options;
use vlie_project_model::TrustPolicy;

/// The options as the tests compare them.
fn read(input: Option<&Value>) -> (Option<usize>, bool, &'static str) {
    let options = Options::read(input);
    let trust = match options.trust {
        TrustPolicy::UserList => "list",
        TrustPolicy::ClientTrusted => "trusted",
        TrustPolicy::ClientUntrusted => "untrusted",
    };
    (options.jobs, options.telemetry, trust)
}

/// What an option that isn't given stands for (SPC-0260): the machine decides about the jobs,
/// nothing is reported, and the user's own list decides about trust.
const DEFAULTS: (Option<usize>, bool, &str) = (None, false, "list");

#[test]
fn each_option_is_read_by_its_key() {
    for (input, expected) in [
        (json!({"jobs": 3}), (Some(3), false, "list")),
        (json!({"telemetry": true}), (None, true, "list")),
        (json!({"telemetry": false}), DEFAULTS),
        (json!({"trusted": true}), (None, false, "trusted")),
        (json!({"trusted": false}), (None, false, "untrusted")),
        (
            json!({"jobs": 1, "telemetry": true, "trusted": true}),
            (Some(1), true, "trusted"),
        ),
    ] {
        assert_eq!(read(Some(&input)), expected, "{input}");
    }
}

/// SPC-0260: an unknown key and a malformed value are ignored one by one, and the others still
/// count. Trust in particular is never given by a value that only looks like `true`.
#[test]
fn a_malformed_option_is_ignored_alone() {
    assert_eq!(read(None), DEFAULTS);
    for input in [
        Value::Null,
        json!([]),
        json!("trusted"),
        json!({}),
        json!({"jobs": -1, "telemetry": "true", "trusted": "true"}),
        json!({"jobs": 1.5, "telemetry": 1, "trusted": 1}),
        json!({"jobs": null, "telemetry": null, "trusted": null}),
        json!({"Jobs": 3, "Telemetry": true, "Trusted": true}),
        json!({"vlie": {"jobs": 3, "telemetry": true, "trusted": true}}),
    ] {
        assert_eq!(read(Some(&input)), DEFAULTS, "{input}");
    }
    let mixed = json!({"jobs": "3", "telemetry": true, "trusted": [], "unknown": 1});
    assert_eq!(read(Some(&mixed)), (None, true, "list"));
}

#[test]
fn jobs_accepts_zero_one_and_usize_max_and_rejects_non_unsigned_integers() {
    for (raw, expected) in [
        (json!(0), Some(0)),
        (json!(1), Some(1)),
        (json!(16), Some(16)),
        (json!(i32::MAX), Some(i32::MAX as usize)),
        (json!(u32::MAX), Some(u32::MAX as usize)),
        (json!(usize::MAX as u64), Some(usize::MAX)),
    ] {
        let parsed = Options::read(Some(&json!({"jobs": raw})));
        assert_eq!(parsed.jobs, expected);
        assert!(!parsed.telemetry);
        assert_eq!(parsed.trust, TrustPolicy::UserList);
    }

    #[cfg(target_pointer_width = "64")]
    {
        let max_u64 = Options::read(Some(&json!({"jobs": u64::MAX})));
        assert_eq!(max_u64.jobs, Some(usize::MAX));
    }

    for malformed in &[
        Value::Null,
        json!(-1),
        json!(i64::MIN),
        json!(0.0),
        json!(1.0),
        json!(2.5),
        json!("-1"),
        json!("0"),
        json!("8"),
        json!(""),
        json!(true),
        json!(false),
        json!([4]),
        json!({"value": 4}),
    ] {
        let parsed = Options::read(Some(&json!({"jobs": malformed})));
        assert_eq!(parsed.jobs, None);
    }
}

#[test]
fn trusted_and_telemetry_require_exact_booleans_and_reject_truthy_substitutes() {
    assert_eq!(
        Options::read(Some(&json!({"trusted": true}))).trust,
        TrustPolicy::ClientTrusted
    );
    assert_eq!(
        Options::read(Some(&json!({"trusted": false}))).trust,
        TrustPolicy::ClientUntrusted
    );
    assert!(Options::read(Some(&json!({"telemetry": true}))).telemetry);
    assert!(!Options::read(Some(&json!({"telemetry": false}))).telemetry);

    for non_bool in &[
        Value::Null,
        json!(0),
        json!(1),
        json!(-1),
        json!(1.0),
        json!("true"),
        json!("false"),
        json!("trusted"),
        json!("untrusted"),
        json!(""),
        json!([true]),
        json!({"trusted": true}),
    ] {
        let parsed = Options::read(Some(&json!({
            "trusted": non_bool,
            "telemetry": non_bool,
        })));
        assert_eq!(parsed.trust, TrustPolicy::UserList);
        assert!(!parsed.telemetry);
    }
}

#[test]
fn all_combinations_and_extra_unknown_keys_parse_each_supported_option_independently() {
    let default_opts = Options::default();
    assert_eq!(default_opts.jobs, None);
    assert!(!default_opts.telemetry);
    assert_eq!(default_opts.trust, TrustPolicy::UserList);

    let jobs_cases = [
        (json!(0), Some(0)),
        (json!(12), Some(12)),
        (json!("bad"), None),
    ];
    let telemetry_cases = [
        (json!(true), true),
        (json!(false), false),
        (json!(1), false),
    ];
    let trust_cases = [
        (json!(true), TrustPolicy::ClientTrusted),
        (json!(false), TrustPolicy::ClientUntrusted),
        (json!("yes"), TrustPolicy::UserList),
    ];

    for (jobs_in, expected_jobs) in &jobs_cases {
        for (tel_in, expected_tel) in &telemetry_cases {
            for (trust_in, expected_trust) in &trust_cases {
                let payload = json!({
                    "jobs": jobs_in,
                    "telemetry": tel_in,
                    "trusted": trust_in,
                    "extraFlag": true,
                    "nested": {"jobs": 99, "trusted": true},
                    "": "ignored",
                });
                let parsed = Options::read(Some(&payload));
                assert_eq!(parsed.jobs, *expected_jobs, "{payload}");
                assert_eq!(parsed.telemetry, *expected_tel, "{payload}");
                assert_eq!(parsed.trust, *expected_trust, "{payload}");
            }
        }
    }
}
