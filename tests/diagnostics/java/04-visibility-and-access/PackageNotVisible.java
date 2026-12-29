//! verdict: javac 27.0.1.1 reject h=f4e33e45fd9ab233 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@10:8
// ===== file: a/module-info.java =====
module a { exports pkga; }
// ===== file: a/pkga/A.java =====
package pkga; public class A {}
// ===== file: b/module-info.java =====
module b {}
// ===== file: b/pkgb/B.java =====
package pkgb;
import pkga.A;
//~^ J04003 owner-module-not-required
public class B { A a; }
