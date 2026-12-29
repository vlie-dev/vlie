//! verdict: javac 27.0.1.1 reject h=43b393c5aa42aed6 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported,-)@10:8
// ===== file: a/module-info.java =====
module a { }
// ===== file: a/pkga/A.java =====
package pkga; public class A {}
// ===== file: b/module-info.java =====
module b { requires a; }
// ===== file: b/pkgb/B.java =====
package pkgb;
import pkga.A;
//~^ J04002 package-not-exported
public class B { A a; }
