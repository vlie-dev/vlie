//! options: --add-exports a/shared=m
//! verdict: javac 27.0.1.1 reject h=2be3f696c4fa1936 compiler.err.package.clash.from.requires@12:1
// ===== file: a/module-info.java =====
module a {}
// ===== file: a/shared/A.java =====
package shared; public class A {}
// ===== file: b/module-info.java =====
module b { exports shared; }
// ===== file: b/shared/B.java =====
package shared; public class B {}
// ===== file: m/module-info.java =====
module m { requires a; requires b; }
//~^ J25007 package-exported-by-two-required-modules
