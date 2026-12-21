//! verdict: javac 25.0.5 reject h=9ea9768a9359c2c5 compiler.err.illegal.start.of.type@2:43
class C { void m(Object y) { int x = (int @Override) y; } }
                                       // ^ J01057 annotation-after-cast-type
