//! tests: J05001 mixed-compilation-scope
//! expect: none
//! verdict: javac 27.0.1.1 reject h=29eda9086e5cdcdb compiler.err.duplicate.class@10:8
// ===== file: a/p/A.java =====
// MODULE: :app
package p;
public class A {}
// ===== file: b/p/A.java =====
package p;
public class A {}
