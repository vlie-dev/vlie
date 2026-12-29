//! verdict: javac 27.0.1.1 reject h=1c9d003a32c23190 compiler.err.ref.ambiguous@2:126
interface I {} interface J {} class C implements I, J {} class T { static void f(I i) {} static void f(J j) {} void g(C c) { f(c); } }
                                                                                                                          // ^^^^ J11006 two-interfaces
