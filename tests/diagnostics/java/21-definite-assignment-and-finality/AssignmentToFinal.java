//! verdict: javac 27.0.1.1 reject h=179a8ddaf910fa81 compiler.err.cant.assign.val.to.var@2:39
class T { void f() { final int x = 1; x = 2; } }
                                   // ^^^^^ J21006 assign-initialized-final
