//! tests: J05015 mixed-compilation-scope
//! expect: none
//! verdict: javac 25.0.5 accept h=a3ddde1829bdd1d1 compiler.warn.pkg-info.already.seen@8:9
// ===== file: a/p/package-info.java =====
// MODULE: :app
package p;
// ===== file: b/p/package-info.java =====
package p;
