//! expect: none
//! verdict: javac 27.0.1.1 accept h=dbd68902ddeb4fc4
class A { interface F<R> { R a(int v); } static <T> void v(F<T[]> g, T[]... a) {} interface S { <A> A[] t(F<A[]> g); } void m(S s) { v(String[]::new, s.t(String[]::new)); } }
