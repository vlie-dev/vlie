//! tests: J04003 owner-module-required
//! expect: none
//! verdict: javac 25.0.5 accept h=0f5417bf4598a756
// ===== file: a/module-info.java =====
module a { exports pkga; }
// ===== file: a/pkga/A.java =====
package pkga; public class A {}
// ===== file: b/module-info.java =====
module b { requires a; }
// ===== file: b/pkgb/B.java =====
package pkgb;
import pkga.A;
public class B { A a; }
