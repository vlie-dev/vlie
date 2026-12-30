//! verdict: javac 27.0.1.1 reject h=31c890aa4f36687c compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:59 compiler.err.illegal.start.of.type@2:62
class C { void m(Object o) { Object x = (Comparable<C> & @Foo) o; } }
//                                                       ^ J01063 annotation-after-ampersand
