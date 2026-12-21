//! verdict: javac 25.0.5 reject h=aac00ca2766f7dcd compiler.err.abstract.cant.be.accessed.directly(-,kindname.method)@2:82
abstract class A { abstract int f(); } class B extends A { int f() { return super.f(); } }
                                                                         // ^^^^^^^^^ J07005 abstract-superclass-method
