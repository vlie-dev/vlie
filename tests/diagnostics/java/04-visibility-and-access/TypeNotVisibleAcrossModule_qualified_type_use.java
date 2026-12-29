//! verdict: javac 27.0.1.1 reject h=edec275dc8dc8a28 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported,-)@11:5
// ===== file: a/module-info.java =====
module a { }
// ===== file: a/pkga/A.java =====
package pkga; public class A {}
// ===== file: b/module-info.java =====
module b { requires a; }
// ===== file: b/pkgb/B.java =====
package pkgb;
public class B {
    pkga.A a;
//~^ J04002 package-not-exported-by-qualified-name
}
