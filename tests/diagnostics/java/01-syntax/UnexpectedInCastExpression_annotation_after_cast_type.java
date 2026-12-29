//! verdict: javac 25.0.5 reject h=089a915cd8cab3be compiler.err.illegal.start.of.type@2:43
class C { void m(Object y) { int x = (int @A) y; } }
                                       // ^ J01057 annotation-after-cast-type
