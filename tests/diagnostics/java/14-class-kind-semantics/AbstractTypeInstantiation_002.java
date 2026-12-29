//! verdict: javac 27.0.1.1 reject h=cfe7b3a5bfd2cada compiler.err.abstract.cant.be.instantiated@2:57
abstract class Shape {} class T { void f() { Object o = new Shape(); } }
                                                     // ^^^^^^^^^^^ J14008 abstract-class
