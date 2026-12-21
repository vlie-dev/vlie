//! tests: J33004 files-of-one-patched-module
//! expect: none
//! verdict: javac 25.0.5 accept h=8ae86a3c9870a565
// ===== file: patchmodule/java.compiler/p/C.java =====
package p;

class C {}
// ===== file: patchmodule/java.compiler/p/D.java =====
package p;

class D {}
