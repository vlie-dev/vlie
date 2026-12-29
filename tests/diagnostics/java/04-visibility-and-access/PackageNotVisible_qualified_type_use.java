//! verdict: javac 27.0.1.1 reject h=cc92c430874c0764 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@11:5
// ===== file: a/module-info.java =====
module a { exports pkga; }
// ===== file: a/pkga/A.java =====
package pkga; public class A {}
// ===== file: b/module-info.java =====
module b {}
// ===== file: b/pkgb/B.java =====
package pkgb;
public class B {
    pkga.A a;
//~^ J04003 owner-module-not-required-by-qualified-name
}
