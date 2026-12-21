//! verdict: javac 25.0.5 reject h=d6a0a76aac4d4a72 compiler.err.var.might.not.have.been.initialized@2:29
class T { void f() { int x; x++; } }
//                          ^ J21001 increment-reads-unassigned
