//! verdict: javac 27.0.1.1 reject h=5e5c09254b5d1f5b compiler.err.illegal.start.of.type@2:58 compiler.err.expected@2:61 compiler.err.not.stmt@2:63
class C { void m(Object o) { Object x = (Comparable<C> & 123) o; } }
//                                                       ^^^ J01063 number-after-ampersand
