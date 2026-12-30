//! verdict: javac 27.0.1.1 reject h=2dd478f04ef02a51 compiler.err.abstract.cant.be.accessed.directly(-,kindname.method)@2:77
abstract class A { abstract void m(); } class B extends A { void m() { super.m(); } }
                                                                    // ^^^^^^^^^ J07005 abstract-superclass-method
