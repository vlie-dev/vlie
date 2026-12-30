//! tests: J25016 package-not-proved-readable-by-missing-requires
//! expect: none
//! verdict: javac 27.0.1.1 reject h=dcff24833fa7dcc3 compiler.err.module.not.found@9:21
// ===== file: a/module-info.java =====
module a { exports shared; }
// ===== file: a/shared/A.java =====
package shared; public class A {}
// ===== file: m/module-info.java =====
module m { requires absent; }
// ===== file: m/shared/M.java =====
package shared; public class M {}
