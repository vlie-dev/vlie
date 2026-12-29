//! expect: none
//! verdict: javac 27.0.1.1 reject h=a31599e2308db6f7 compiler.err.module.not.found.on.module.source.path@4:1 compiler.err.not.in.module.on.module.source.path@6:1 compiler.err.not.in.module.on.module.source.path@8:1
// ===== file: src/main/java/module-info.java =====
module m { exports p; }
// ===== file: src/main/java/p/A.java =====
package p; public class A {}
// ===== file: src/test/java/p/ATest.java =====
package p; public class ATest {}
