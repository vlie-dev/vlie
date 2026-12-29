//! verdict: javac 27.0.1.1 reject h=6e4a01757a1f1730 compiler.err.recursive.ctor.invocation@2:17
class B { B() { this(); } }
             // ^^^^^^ J24004 self-invocation
