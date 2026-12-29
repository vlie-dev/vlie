//! expect: none
//! verdict: javac 27.0.1.1 accept h=ca8d7bd70aa7d845
class A<T> {} class B<K> extends A<String> {} class X<L> { X(A<L> a) { this(new B<>()); } X(B<L> b) {} }
