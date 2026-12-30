//! verdict: javac 27.0.1.1 reject h=658ddc02c7c470c1 compiler.err.varargs.must.be.last@2:29
class Foo { void foo(int... a, String... b) {} }
                 // ^^^^^^^^^^^^^^^^^^^^^^^ J02005 two-varargs
