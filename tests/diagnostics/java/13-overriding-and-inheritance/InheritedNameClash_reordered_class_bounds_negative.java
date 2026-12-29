//! expect: none
//! verdict: javac 27.0.1.1 accept h=cd0f1da5feb54d53
abstract class A { abstract <T extends Iterable & Cloneable> void f(); } abstract class B extends A { abstract <T extends Cloneable & Iterable> void f(); }
