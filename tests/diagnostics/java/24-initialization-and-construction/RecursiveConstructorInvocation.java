//! verdict: javac 25.0.5 reject h=77ee835081d07002 compiler.err.recursive.ctor.invocation@2:39
class A { A() { this(1); } A(int x) { this(); } }
                                   // ^^^^^^ J24004 two-constructor-cycle
