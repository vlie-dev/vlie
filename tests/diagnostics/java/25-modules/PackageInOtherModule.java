//! tests: J25016 package-in-unread-modules
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f43b797d3987fb98
// ===== file: a/module-info.java =====
module a { exports p; }
// ===== file: a/p/A.java =====
package p; public class A {}
// ===== file: b/module-info.java =====
module b { exports p; }
// ===== file: b/p/B.java =====
package p; public class B {}
