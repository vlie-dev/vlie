// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask::exit_code;
    use std::process::{Command as Process, ExitCode};

    fn run(script: &str) -> ExitCode {
        let status = Process::new("sh").args(["-c", script]).status();
        exit_code(status.expect("a shell"))
    }

    /// The caller of a forwarded job sees the job's own status, and of a job
    /// that a signal ended, 128 and the signal, as from a shell.
    #[test]
    fn a_forwarded_job_keeps_its_exit_status() {
        for code in [0, 1, 2, 101, 255] {
            assert_eq!(run(&format!("exit {code}")), ExitCode::from(code));
        }
        assert_eq!(run("kill -TERM $$"), ExitCode::from(143));
    }
}
