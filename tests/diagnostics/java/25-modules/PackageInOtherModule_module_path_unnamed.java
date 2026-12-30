//! options: --add-modules liba
//! verdict: javac 27.0.1.1 reject h=798e787b6e45c3e7 compiler.err.package.in.other.module@8:1
// ===== file: modulepath/liba/module-info.java =====
module liba { exports shared; }
// ===== file: modulepath/liba/shared/A.java =====
package shared; public class A {}
// ===== file: shared/B.java =====
package shared; public class B {}
//~^ J25016 module-path-package-in-unnamed-module
