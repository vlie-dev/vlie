//! verdict: javac 27.0.1.1 reject h=2d7761a6f6a027ee compiler.err.package.clash.from.requires@13:1
// ===== file: a/module-info.java =====
module a { requires transitive b; }
// ===== file: b/module-info.java =====
module b { exports shared; }
// ===== file: b/shared/B.java =====
package shared; public class B {}
// ===== file: c/module-info.java =====
module c { exports shared; }
// ===== file: c/shared/C.java =====
package shared; public class C {}
// ===== file: m/module-info.java =====
module m { requires a; requires c; }
//~^ J25007 package-exported-by-two-required-modules
