//! verdict: javac 27.0.1.1 reject h=f537349de9f43e6e compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@3:33
class Foo {}
class A { void m() { Object o = Foo; } }
                             // ^^^ J08006 initializer
