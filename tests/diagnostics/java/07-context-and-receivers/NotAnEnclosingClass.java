//! verdict: javac 27.0.1.1 reject h=2c6800c036878996 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:41
class A { class B { Object f() { return Nope.this; } } }
                                     // ^^^^ J07003
