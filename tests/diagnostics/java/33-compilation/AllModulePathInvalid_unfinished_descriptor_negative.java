//! tests: J33022 all-module-path-with-a-syntax-error-in-the-descriptor
//! options: --add-modules ALL-MODULE-PATH -XDshould-stop.ifError=INIT
//! module-source-path: none
//! verdict: javac 27.0.1.1 reject h=41562677f303e984 compiler.err.expected@9:22
// Normal javac stops after a syntax error, so the descriptor's own error
// is the only one. Use its normal error-stop phase for this fixture.
// ===== file: m/module-info.java =====
module m {
    requires java.sql
//~^ J01001
}
