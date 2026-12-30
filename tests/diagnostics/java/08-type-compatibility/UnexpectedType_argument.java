//! verdict: javac 27.0.1.1 reject h=37cb821775a8b46c compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@3:44
class Foo {}
class A { void g(Object o) {} void f() { g(Foo); } }
                                        // ^^^ J08006 argument
