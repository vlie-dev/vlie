//! expect: none
//! verdict: javac 27.0.1.1 accept h=3e563e69ecc689b8
// ===== file: a/module-info.java =====
module a { exports p; }
// ===== file: a/p/A.java =====
package p; public class A {}
// ===== file: b/module-info.java =====
module b { exports q; }
// ===== file: b/q/B.java =====
package q; public class B {}
