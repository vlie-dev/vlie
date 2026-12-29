//! module-source-path: none
//! tests: J25046 single-module-compilation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bf7ecfb6a877a895
// ===== file: m/module-info.java =====
module m {}
// ===== file: m/p/A.java =====
package p;

class A {}
// ===== file: C.java =====
package q;

class C {}
