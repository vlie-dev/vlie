//! tests: J25004 nested-package
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f778869e33938e1e
// ===== file: m/module-info.java =====
module m { exports p; exports p.q; }
// ===== file: m/p/A.java =====
package p; public class A {}
// ===== file: m/p/q/B.java =====
package p.q; public class B {}
