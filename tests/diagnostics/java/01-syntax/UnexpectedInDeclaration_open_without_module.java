//! module-source-path: none
//! verdict: javac 25.0.5 reject h=43d313b3a83f51a1 compiler.err.expected.module@4:6
// ===== file: module-info.java =====
open m {}
//~^ J01027 open-without-module
