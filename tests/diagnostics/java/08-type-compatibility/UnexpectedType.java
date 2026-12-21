//! verdict: javac 25.0.5 reject h=49d54709e4a0cb16 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@3:31
class Foo {}
class A { Object m() { return Foo; } }
                           // ^^^ J08006 return-value
