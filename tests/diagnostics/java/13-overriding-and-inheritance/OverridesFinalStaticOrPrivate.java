//! verdict: javac 25.0.5 reject h=3715255a17e2007f compiler.err.override.meth(compiler.misc.cant.override,-)@2:56
class A { final void f() {} } class B extends A { void f() {} }
                                                    // ^ J13007 final-method
