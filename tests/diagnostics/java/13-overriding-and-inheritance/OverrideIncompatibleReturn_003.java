//! verdict: javac 25.0.5 reject h=9dc58341f746e4b9 compiler.err.override.incompatible.ret(compiler.misc.cant.override,-)@2:85
class X {} class Y {} class P { X g(int n) { return null; } } class Q extends P { Y g(int n) { return null; } }
                                                                                 // ^ J13004 unrelated-return-type
