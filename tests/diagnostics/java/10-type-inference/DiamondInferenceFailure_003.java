//! verdict: javac 27.0.1.1 reject h=74b8a56950a7c7b2 compiler.err.cant.apply.diamond.1(compiler.misc.diamond.non.generic,-)@3:37
class Outer { static class Inner {} }
class A { void f() { new Outer.Inner<>(); } }
                  // ^^^^^^^^^^^^^^^^^^^ J10001 non-generic-member-class
