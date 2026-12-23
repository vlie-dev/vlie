//! module-source-path: none
//! verdict: javac 25.0.5 reject h=e2ad15e9b24603e6 compiler.err.expected.module@4:6
// ===== file: module-info.java =====
open m {}
//~^ J01006 open-without-module
