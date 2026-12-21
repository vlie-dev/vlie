//! verdict: javac 25.0.5 reject h=f8467adee9c755a9 compiler.err.varargs.must.be.last@2:32
class Foo { void bar(String... strs, int count) {} }
                  // ^^^^^^^^^^^^^^ J02004 fixed-after-vararg-in-method
