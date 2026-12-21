//! verdict: javac 25.0.5 reject h=df7ea32bf8973082 compiler.err.varargs.must.be.last@2:29
class Foo { void foo(int... a, int b) {} }
                  // ^^^^^^^^ J02004 fixed-after-vararg-in-method
