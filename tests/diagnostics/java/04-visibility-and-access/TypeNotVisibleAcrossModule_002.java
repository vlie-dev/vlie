//! verdict: javac 27.0.1.1 reject h=f947d8357f45dfa1 compiler.warn.module.not.found@3:28 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported.to.module,-)@10:8
// ===== file: a/module-info.java =====
module a { exports pkga to c; }
// ===== file: a/pkga/A.java =====
package pkga; public class A {}
// ===== file: b/module-info.java =====
module b { requires a; }
// ===== file: b/pkgb/B.java =====
package pkgb;
import pkga.A;
//~^ J04002 package-exported-to-another-module
public class B { A a; }
