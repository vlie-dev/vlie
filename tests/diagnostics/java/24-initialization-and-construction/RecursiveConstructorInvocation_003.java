//! verdict: javac 27.0.1.1 reject h=e4f933d4fd6d626c compiler.err.recursive.ctor.invocation@2:71
class C { C() { this(1, 2); } C(int a, int b) { this(1); } C(int a) { this(); } }
                                                                   // ^^^^^^ J24004 three-constructor-cycle
