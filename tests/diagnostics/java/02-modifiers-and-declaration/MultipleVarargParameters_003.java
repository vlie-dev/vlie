//! verdict: javac 27.0.1.1 reject h=b31d42aa36a17cb8 compiler.err.varargs.must.be.last@2:29 compiler.err.varargs.must.be.last@2:39
class Foo { void baz(int... a, int... b, int... c) {} }
                 // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J02005
