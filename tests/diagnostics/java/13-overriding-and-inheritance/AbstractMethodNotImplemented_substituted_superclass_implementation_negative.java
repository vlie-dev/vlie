//! expect: none
//! verdict: javac 27.0.1.1 accept h=7b33970cd9674719
abstract class C<T> { abstract void f(T t); void f(String s) {} } class D extends C<String> {}
