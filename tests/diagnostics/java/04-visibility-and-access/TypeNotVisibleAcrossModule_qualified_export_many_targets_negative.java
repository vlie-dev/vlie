//! tests: J04002 package-exported-to-several-modules
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e6552f18e0f2e749 compiler.warn.module.not.found@5:31
// ===== file: a/module-info.java =====
module a { exports pkga to b, c, d; }
// ===== file: a/pkga/A.java =====
package pkga; public class A {}
// ===== file: b/module-info.java =====
module b { requires a; }
// ===== file: b/pkgb/B.java =====
package pkgb;
import pkga.A;
public class B { A a; }
// ===== file: d/module-info.java =====
module d { requires a; }
// ===== file: d/pkgd/D.java =====
package pkgd;
import pkga.A;
public class D { A a; }
