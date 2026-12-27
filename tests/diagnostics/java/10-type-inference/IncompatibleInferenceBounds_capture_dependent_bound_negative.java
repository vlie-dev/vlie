//! expect: none
//! verdict: javac 25.0.5 accept h=eb810de242c2d901
class O { class A<T, S extends T> {} void m(A<?, ?> x) { b(x); } <T, S extends T> void b(A<T, S> x) {} }
