//! tests: J05015 package-infos-in-two-modules
//! expect: none
//! verdict: javac 27.0.1.1 accept h=401b9505c8a75be4
// ===== file: a/module-info.java =====
module a {}
// ===== file: a/p/A.java =====
package p;

class A {}
// ===== file: a/p/package-info.java =====
package p;
// ===== file: b/module-info.java =====
module b {}
// ===== file: b/p/B.java =====
package p;

class B {}
// ===== file: b/p/package-info.java =====
package p;
