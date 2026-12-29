//! verdict: javac 27.0.1.1 reject h=a5974527bc464ada compiler.err.cant.apply.diamond.1(compiler.misc.diamond.non.generic,-)@3:29
class Foo {}
class A { void f() { new Foo<>(); } }
                  // ^^^^^^^^^^^ J10001 non-generic-class
