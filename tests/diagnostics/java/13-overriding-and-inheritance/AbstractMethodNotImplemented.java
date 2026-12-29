//! verdict: javac 27.0.1.1 reject h=f6ea40f42137b103 compiler.err.does.not.override.abstract@2:41
abstract class A { abstract void m(); } class B extends A {}
                                     // ^^^^^^^ J13008 abstract-class-method
