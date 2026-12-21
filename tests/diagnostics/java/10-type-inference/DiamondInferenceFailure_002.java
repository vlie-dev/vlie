//! verdict: javac 25.0.5 reject h=23a0cd3d6d7091e3 compiler.err.cant.apply.diamond.1(compiler.misc.diamond.non.generic,-)@3:38
class Foo { Foo(int x) {} }
class A { Object f() { return new Foo<>(1); } }
                           // ^^^^^^^^^^^^ J10001 non-generic-class
