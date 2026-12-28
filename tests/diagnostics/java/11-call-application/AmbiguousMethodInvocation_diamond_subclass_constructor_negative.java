//! expect: none
//! verdict: javac 25.0.5 accept h=ca8d7bd70aa7d845
class A<T> {} class B<K> extends A<String> {} class X<L> { X(A<L> a) { this(new B<>()); } X(B<L> b) {} }
