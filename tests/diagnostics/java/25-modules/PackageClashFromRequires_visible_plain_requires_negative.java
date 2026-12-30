//! tests: J25007 package-behind-a-plain-requires
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7ffbad1559773f15
// ===== file: a/module-info.java =====
module a { requires b; }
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
