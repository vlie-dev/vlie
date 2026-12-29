//! tests: J33012 module-option-names-no-module-on-the-path
//! options: -m m2
//! compilation: J33012
//! verdict: javac 27.0.1.1 reject h=25e66ab5f1d81826 compiler.err.module.not.found.in.module.source.path@0:0
// ===== file: m1/module-info.java =====
module m1 {
}
// ===== file: m1/p/C.java =====
package p;

public class C {
}
