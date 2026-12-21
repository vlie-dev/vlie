//! verdict: javac 25.0.5 reject h=8de367e1fe021a41 compiler.err.varargs.must.be.last@2:32
class Foo { void bar(Object... x, Object... y) {} }
                 // ^^^^^^^^^^^^^^^^^^^^^^^^^^ J02005 two-varargs
