//! tests: J33021 system-module-not-resolved
//! source: 27
//! options: --add-exports java.sql/java.sql=m --add-reads m=java.sql
//! compilation: J33021 J33021
//! verdict: javac 27.0.1.1 accept h=5e2c9d4dcb45f974 compiler.warn.module.for.option.not.found@0:0 compiler.warn.module.for.option.not.found@0:0
// javac finds java.sql and doesn't resolve it, because m doesn't require it.
// ===== file: m/module-info.java =====
module m {
}
