// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_extension_abi::*;

use super::support::empty_class;

#[test]
fn no_extensions_checks_cancellation_before_not_loaded() {
    let host = NoExtensions;
    assert!(host.extensions().is_empty());
    let cls = empty_class();
    assert_eq!(
        host.evaluate("lombok", &cls, &|| true),
        Err(CallError::Cancelled)
    );
    assert_eq!(
        host.evaluate("lombok", &cls, &|| false),
        Err(CallError::Failed(PluginFailure::NotLoaded("lombok".into())))
    );
}

#[test]
fn qualified_name_candidates_extracts_dotted_tokens() {
    let found: Vec<&str> = qualified_name_candidates("").collect();
    assert!(found.is_empty());
    let found: Vec<&str> = qualified_name_candidates("... .foo. bar").collect();
    assert!(found.is_empty());
    let found: Vec<&str> =
        qualified_name_candidates("lombok.Getter, com.acme.Outer$Inner.f();").collect();
    assert_eq!(found, ["lombok.Getter", "com.acme.Outer$Inner.f"]);
}

#[test]
fn abi_candidates_keep_order_repetition_and_non_ascii_names() {
    let found: Vec<_> =
        qualified_name_candidates(" .α.β.., x.$Y_; x.$Y_; z..T; 1.2; a-b; .孤. ").collect();
    assert_eq!(found, ["α.β", "x.$Y_", "x.$Y_", "z..T", "1.2"]);
}

// A candidate scanner is deliberately conservative, not a Java parser.
// Generated tokens exercise every separator and leading/trailing dot count.
#[test]
fn abi_candidates_preserve_generated_dotted_tokens() {
    for left in ["A", "_", "$", "β", "42"] {
        for right in ["B", "_", "$", "中", "9"] {
            for separator in [" ", "\n", ":", "/", "🦀", "-"] {
                let expected = format!("{left}.{right}");
                let text = format!("..{expected}..{separator}{left}{separator}{right}");
                let actual: Vec<_> = qualified_name_candidates(&text).collect();
                assert_eq!(actual, [expected.as_str()], "{text:?}");
            }
        }
    }
}

#[test]
fn abi_plugin_failure_messages_preserve_the_reason_and_bound() {
    let failures = [
        (
            PluginFailure::NotLoaded("missing".into()),
            "extension missing is not loaded",
        ),
        (
            PluginFailure::Error("trap".into()),
            "it raised an error: trap",
        ),
        (
            PluginFailure::StepBudget(u64::MAX),
            "it ran more than 18446744073709551615 ticks",
        ),
        (PluginFailure::HeapBudget(0), "its heap grew past 0 bytes"),
        (
            PluginFailure::StepBudget(82_430),
            "it ran more than 82430 ticks",
        ),
        (
            PluginFailure::HeapBudget(1024),
            "its heap grew past 1024 bytes",
        ),
        (
            PluginFailure::Invalid("bad member".into()),
            "it returned invalid output: bad member",
        ),
    ];
    for (failure, message) in failures {
        assert_eq!(failure.to_string(), message);
        let error = CallError::from(failure.clone());
        assert_eq!(error, CallError::Failed(failure));
        assert_eq!(error.to_string(), message);
        assert_ne!(error, CallError::Cancelled);
    }
    assert_eq!(
        CallError::Cancelled.to_string(),
        "the plugin call was cancelled"
    );
}
