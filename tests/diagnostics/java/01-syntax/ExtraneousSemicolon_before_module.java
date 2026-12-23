//! module-source-path: none
//! verdict: javac 25.0.5 reject h=0939e1e663bdafb5 compiler.err.extraneous.semicolon@4:1
// ===== file: module-info.java =====
;module m {}
//~^ J01083 semicolon-before-module
