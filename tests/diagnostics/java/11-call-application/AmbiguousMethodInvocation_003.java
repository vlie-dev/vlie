//! verdict: javac 25.0.5 reject h=6e637549f95b81d7 compiler.err.ref.ambiguous@2:129
interface I {} interface J {} class C implements I, J {} class T { void f(I i) {} void f(J j) {} void f(int x) {} void g(C c) { f(c); } }
                                                                                                                             // ^^^^ J11006 two-interfaces
