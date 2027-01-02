//! tests: J33021 system-module-not-resolved-at-release
//! release: 27
//! options: --add-exports java.sql/java.sql=m
//! compilation: J33021
//! verdict: javac 27.0.1.1 accept h=8ba891132120ba9c compiler.warn.module.for.option.not.found@0:0
// The check of --release comes second, for a module the compilation resolves.
// ===== file: m/module-info.java =====
module m {
}
