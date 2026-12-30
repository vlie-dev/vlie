//! verdict: javac 27.0.1.1 reject h=d37983dadcc5e2cf compiler.err.package.in.other.module@9:1
// ===== file: modulepath/liba/module-info.java =====
module liba { exports shared; }
// ===== file: modulepath/liba/shared/A.java =====
package shared; public class A {}
// ===== file: m/module-info.java =====
module m { requires liba; }
// ===== file: m/shared/B.java =====
package shared; public class B {}
//~^ J25016 package-exported-by-a-read-module
