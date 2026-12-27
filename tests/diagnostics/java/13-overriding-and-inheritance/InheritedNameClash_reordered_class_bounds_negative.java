//! expect: none
//! verdict: javac 25.0.5 accept h=cd0f1da5feb54d53
abstract class A { abstract <T extends Iterable & Cloneable> void f(); } abstract class B extends A { abstract <T extends Cloneable & Iterable> void f(); }
