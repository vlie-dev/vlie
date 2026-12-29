//! tests: J33004 files-of-two-patched-modules
//! compilation: J33004
//! verdict: javac 27.0.1.1 reject h=053ff5e5c09299e1 compiler.err.too.many.patched.modules@0:0
// ===== file: patchmodule/java.compiler/p/C.java =====
package p;

class C {}
// ===== file: patchmodule/jdk.compiler/p/D.java =====
package p;

class D {}
