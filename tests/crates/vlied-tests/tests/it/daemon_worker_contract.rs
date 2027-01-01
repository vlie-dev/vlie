// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie::daemon::Call;
use vlie::handoff::Handoff;
use vlied::daemon::worker::worker_handoff;

#[test]
fn worker_handoff_forwards_stdout_and_stderr_terminal_state() {
    let _cache = crate::engine_test_cache();
    for (stdout_terminal, stderr_terminal) in [(true, true), (true, false), (false, true)] {
        let call = Call {
            request_id: vlie::daemon::RequestId::generate(),
            client_pid: std::process::id(),
            engine: "/bin/vlied".into(),
            args: vec!["check".into()],
            path_map: Vec::new(),
            directory: ".".into(),
            environment: Vec::new(),
            umask: Some(0o022),
            stdout_terminal,
            stderr_terminal,
            one_stream: false,
            no_release_check: false,
        };
        let handoff = worker_handoff(&call, None, &Handoff::default());
        assert_eq!(handoff.stdout_terminal, Some(stdout_terminal));
        assert_eq!(handoff.stderr_terminal, Some(stderr_terminal));
    }
}
