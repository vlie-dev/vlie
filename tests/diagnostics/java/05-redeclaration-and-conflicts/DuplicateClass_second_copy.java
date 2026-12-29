//! tests: J05001 second-copy-in-compile-order
//! compilation: J33004
//! verdict: javac 27.0.1.1 reject h=c25328a421943784 compiler.err.too.many.patched.modules@0:0 compiler.err.duplicate.class@11:1
// ===== file: patchmodule/java.compiler/p/C.java =====
package p;

class C {}
// ===== file: patchmodule/jdk.compiler/p/C.java =====
package p;

class C {}
//~^ J05001 second-copy-in-compile-order
