//! module-source-path: none
//! verdict: javac 25.0.5 reject h=208f334845d3a766 compiler.err.expected@4:12
// ===== file: module-info.java =====
module m {} class A {}
//~^ J01039 type-after-the-module
