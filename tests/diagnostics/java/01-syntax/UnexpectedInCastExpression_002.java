//! verdict: javac 25.0.5 reject h=6735e5ac0cac21c4 compiler.err.illegal.start.of.type@2:45
class C { void m(Object y) { long x = (long @X) y; } }
                                         // ^ J01057 annotation-after-cast-type
