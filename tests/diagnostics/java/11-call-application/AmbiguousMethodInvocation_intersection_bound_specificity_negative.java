//! expect: none
//! verdict: javac 27.0.1.1 accept h=99acb2c660624f8f
interface B1<E> {} interface B2<E> {} class A<E extends Cloneable> { <P, K extends B1<E> & B2<P>> void m(K k, P p) { E e = null; m(k, e); } void m(B1<E> k, E e) {} }
