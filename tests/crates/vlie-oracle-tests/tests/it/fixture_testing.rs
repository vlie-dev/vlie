// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use vlie_fixtures::testing::lacks;

    #[test]
    fn a_present_prerequisite_never_skips() {
        assert!(!lacks("a tool this test never needs", true));
    }

    /// Off CI an absent prerequisite skips; on CI the same call fails the
    /// test, so the branch this test can observe depends on the environment.
    #[test]
    fn an_absent_prerequisite_skips_off_ci_and_fails_on_ci() {
        let outcome = std::panic::catch_unwind(|| lacks("a tool no machine has", false));
        if std::env::var_os("CI").is_some() {
            assert!(
                outcome.is_err(),
                "CI must fail a test whose prerequisite is absent"
            );
        } else {
            assert_eq!(outcome.ok(), Some(true));
        }
    }
}
