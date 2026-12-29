//! tests: J04002 package-exported-to-this-module
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6b4abbfbdea3410a
// ===== file: a/module-info.java =====
module a { exports pkga to b; }
// ===== file: a/pkga/A.java =====
package pkga; public class A {}
// ===== file: b/module-info.java =====
module b { requires a; }
// ===== file: b/pkgb/B.java =====
package pkgb;
import pkga.A;
public class B { A a; }
