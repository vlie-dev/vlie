// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_extension_starlark::{
    LoadError,
    args::{ArgDeclError, ArgError},
};
use vlie_script_execution::ScriptError;

#[test]
fn execution_errors_preserve_context_in_their_public_messages() {
    let cases = [
        (ScriptError::Load("syntax failure".into()), "syntax failure"),
        (
            ScriptError::Declaration("unknown argument type".into()),
            "the script's `ARGS` is invalid: unknown argument type",
        ),
        (
            ScriptError::Target {
                name: "decl".into(),
                reason: "ambiguous".into(),
            },
            "argument `decl`: ambiguous",
        ),
        (ScriptError::Raised("bad edit".into()), "bad edit"),
        (ScriptError::InvalidOverlay("bad path".into()), "bad path"),
        (
            ScriptError::Ticks {
                ticks: 999,
                call: None,
            },
            "script ran more than 999 ticks",
        ),
        (
            ScriptError::Ticks {
                ticks: 1000,
                call: Some("workspace.files".into()),
            },
            "script ran more than 1,000 ticks at its call to `workspace.files`",
        ),
        (
            ScriptError::Ticks {
                ticks: u64::MAX,
                call: None,
            },
            "script ran more than 18,446,744,073,709,551,615 ticks",
        ),
        (
            ScriptError::Heap { bytes: 1_000_000 },
            "script's heap grew past 1,000,000 bytes",
        ),
        (
            ScriptError::Deadline {
                seconds: 3,
                single_call: false,
            },
            "script ran past its 3-second deadline",
        ),
        (
            ScriptError::Deadline {
                seconds: 3,
                single_call: true,
            },
            "script ran past its 3-second deadline in a single native call",
        ),
        (
            ScriptError::ResultSize {
                chars: 60_001,
                bound: 60_000,
            },
            "script result is 60,001 characters, over the 60,000-character bound",
        ),
        (
            ScriptError::Unrenderable("function".into()),
            "the script's result can't be written as JSON: function",
        ),
        (
            ScriptError::Watch("thread creation failed".into()),
            "the thread that watches the run's deadline didn't start: thread creation failed",
        ),
        (ScriptError::Cancelled, "the run was cancelled"),
        (
            ScriptError::Conflict,
            "the workspace changed during the transaction",
        ),
        (
            ScriptError::ChangedTwice,
            "the workspace changed twice during the run; rerun when edits settle",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn errors_from_runtime_and_argument_ports_keep_their_kind() {
    assert_eq!(
        ScriptError::from(LoadError::Budget),
        ScriptError::Load("the file ran past its budget while loading".into())
    );
    let declaration = ArgDeclError::Name("!".into());
    let message = declaration.to_string();
    assert_eq!(
        ScriptError::from(declaration),
        ScriptError::Declaration(message)
    );
    let invocation = ArgError::Repeated("x".into());
    assert_eq!(
        ScriptError::from(invocation.clone()),
        ScriptError::Args(invocation)
    );
}

#[test]
fn ambiguous_target_message_omits_examples_when_targets_empty() {
    let error = ScriptError::ambiguous_target("at", "A", 2, &[]);
    assert_eq!(
        error,
        ScriptError::Target {
            name: "at".into(),
            reason: "`A` selects 2 declarations".into()
        }
    );
    assert_eq!(
        error.to_string(),
        "argument `at`: `A` selects 2 declarations"
    );
    let error =
        ScriptError::ambiguous_target("decl", "A", 2, &["`p.A`".to_owned(), "`q.A`".to_owned()]);
    assert_eq!(
        error,
        ScriptError::Target {
            name: "decl".into(),
            reason: "`A` selects 2 declarations, such as `p.A`, `q.A`".into()
        }
    );
    assert_eq!(
        error.to_string(),
        "argument `decl`: `A` selects 2 declarations, such as `p.A`, `q.A`"
    );
    let error = ScriptError::ambiguous_target(
        "member",
        "f",
        6,
        &["`z.A#f`".to_owned(), "`a.B#f`".to_owned()],
    );
    assert_eq!(
        error.to_string(),
        "argument `member`: `f` selects 6 declarations, such as `z.A#f`, `a.B#f`"
    );
}

#[test]
fn overlay_and_transaction_host_errors_preserve_every_public_message() {
    use vlie_script_execution::snapshot::{OverlayError, TransactionHostError};

    for (error, message) in [
        (
            OverlayError::Invalid("invalid overlay".into()),
            "invalid overlay",
        ),
        (OverlayError::Cancelled, "overlay check was cancelled"),
        (OverlayError::Changed, "the workspace changed"),
        (
            OverlayError::Failed("analysis failed".into()),
            "analysis failed",
        ),
    ] {
        assert_eq!(error.to_string(), message);
    }
    for (error, message) in [
        (
            TransactionHostError::OutsideWorkspace,
            "path is outside the workspace",
        ),
        (TransactionHostError::NoWorkspace, "no workspace"),
        (
            TransactionHostError::FixNotFound("add-import:p.A".into()),
            "no offered fix has identifier add-import:p.A",
        ),
        (
            TransactionHostError::AmbiguousFix("add-import:p.A".into()),
            "fix identifier add-import:p.A matches multiple edits",
        ),
        (
            TransactionHostError::Host(Box::new(std::io::Error::other("host failed"))),
            "host failed",
        ),
    ] {
        assert_eq!(error.to_string(), message);
    }
}
