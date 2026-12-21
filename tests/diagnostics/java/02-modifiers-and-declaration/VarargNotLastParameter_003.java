//! verdict: javac 25.0.5 reject h=debcc57eb09f7d56 compiler.err.varargs.must.be.last@2:32
class Foo { void baz(Object... args, String suffix) {} }
                  // ^^^^^^^^^^^^^^ J02004 fixed-after-vararg-in-method
