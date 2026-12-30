//! verdict: javac 27.0.1.1 reject h=217b5c86f688ecc7 compiler.err.illegal.start.of.type@2:58 compiler.err.illegal.start.of.expr@2:60 compiler.err.not.stmt@2:62
class C { void m(Object o) { Object x = (Comparable<C> & ++) o; } }
//                                                       ^^ J01063 operator-after-ampersand
