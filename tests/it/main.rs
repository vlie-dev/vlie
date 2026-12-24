//! The `vlie` binary's integration tests, built as one test binary so a
//! change relinks one executable instead of one per file.

mod check_cli;
mod doctor_cli;
mod exit_codes;
mod init_cli;
mod kmp_metadata;
mod kotlin_source_sets;
mod lsp_process;
mod mcp_process;
mod multiplatform;
mod smoke;
mod sync_cli;
mod trust_cli;

/// Path to the `vlie` binary, honoring `NEXTEST_BIN_EXE_vlie` (and runtime
/// `CARGO_BIN_EXE_vlie`) when replaying a `cargo-nextest` archive on another
/// runner, and falling back to the compile-time `CARGO_BIN_EXE_vlie`.
pub(crate) fn vlie_bin() -> String {
    std::env::var("NEXTEST_BIN_EXE_vlie")
        .or_else(|_| std::env::var("CARGO_BIN_EXE_vlie"))
        .unwrap_or_else(|_| env!("CARGO_BIN_EXE_vlie").to_owned())
}
