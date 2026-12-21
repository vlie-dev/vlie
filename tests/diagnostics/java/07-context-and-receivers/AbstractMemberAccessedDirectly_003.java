//! verdict: javac 25.0.5 reject h=1e47813a3ce618bd compiler.err.abstract.cant.be.accessed.directly(-,kindname.method)@2:88
abstract class A { abstract String g(); } class B extends A { String g() { return super.g(); } }
                                                                               // ^^^^^^^^^ J07005 abstract-superclass-method
