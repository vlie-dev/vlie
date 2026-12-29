//! verdict: javac 27.0.1.1 reject h=1973f5f7f6864f98 compiler.err.ref.ambiguous@2:98
interface A { int x = 1; } interface B { int x = 2; } class C implements A, B { int f() { return x; } }
                                                                                              // ^ J06003 field-from-two-interfaces
