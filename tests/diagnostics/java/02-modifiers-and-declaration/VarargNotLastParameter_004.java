//! verdict: javac 25.0.5 reject h=935141cd3343d70f compiler.err.varargs.must.be.last@2:24
class Foo { Foo(int... a, int b) {} }
             // ^^^^^^^^ J02004 fixed-after-vararg-in-constructor
