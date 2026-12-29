//! tests: J25038 one-descriptor-per-compilation
//! module-source-path: none
//! expect: none
//! verdict: javac 27.0.1.1 accept h=99b4235eb7696342
// ===== file: p1/module-info.java =====
module first { exports p1; }
// ===== file: p1/p1/A.java =====
package p1;

public class A {}
