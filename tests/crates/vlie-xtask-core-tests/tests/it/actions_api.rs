// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::xtask_external::ScriptedCalls;
use vlie_xtask_core::actions::{Message, write_message};

#[test]
fn action_messages_select_the_destination_and_preserve_lines() {
    let mut calls = ScriptedCalls::new([Ok(()), Ok(()), Ok(()), Ok(())]);
    for message in [
        Message::Output {
            name: "result",
            value: "a=b",
        },
        Message::Environment {
            name: "PATH_SUFFIX",
            value: "a b",
        },
        Message::Path("/tools/bin"),
        Message::Summary("# Title\n\nText"),
    ] {
        write_message(&message, |file, text| {
            calls.call((file.to_owned(), text.to_owned())).unwrap()
        })
        .unwrap();
    }
    assert_eq!(
        calls.calls(),
        [
            ("GITHUB_OUTPUT".to_owned(), "result=a=b".to_owned()),
            ("GITHUB_ENV".to_owned(), "PATH_SUFFIX=a b".to_owned()),
            ("GITHUB_PATH".to_owned(), "/tools/bin".to_owned()),
            (
                "GITHUB_STEP_SUMMARY".to_owned(),
                "# Title\n\nText".to_owned()
            ),
        ]
    );
}

#[test]
fn action_messages_reject_injected_assignments_before_writing() {
    for message in [
        Message::Output {
            name: "name\nOTHER",
            value: "value",
        },
        Message::Output {
            name: "name=OTHER",
            value: "value",
        },
        Message::Output {
            name: "name<<END",
            value: "value",
        },
        Message::Output {
            name: "name\0",
            value: "value",
        },
        Message::Environment {
            name: "",
            value: "value",
        },
        Message::Environment {
            name: " ",
            value: "value",
        },
        Message::Environment {
            name: "NAME",
            value: "value\rOTHER=value",
        },
        Message::Environment {
            name: "NAME",
            value: "value\0",
        },
        Message::Path("/tools\n/other"),
        Message::Path(""),
        Message::Path("/tools\0"),
    ] {
        let error =
            write_message(&message, |_, _| panic!("invalid message reached sink")).unwrap_err();
        assert!(!error.to_string().is_empty());
    }
}

#[test]
fn action_messages_propagate_sink_errors() {
    let error =
        write_message(&Message::Summary("text"), |_, _| anyhow::bail!("disk full")).unwrap_err();
    assert_eq!(error.to_string(), "disk full");
}
