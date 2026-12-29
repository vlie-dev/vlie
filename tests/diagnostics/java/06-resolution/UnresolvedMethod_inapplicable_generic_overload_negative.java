//! expect: none
//! verdict: javac 27.0.1.1 accept h=6d1a1a03bc6d7382
abstract class A<K extends A<?>> { void m(K x) { String s = f(x).trim(); } abstract <T extends A<S>, S extends A<?>> void f(A<T> x); abstract String f(Object x); }
