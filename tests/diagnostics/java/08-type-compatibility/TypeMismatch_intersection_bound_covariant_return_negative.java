//! tests: J08001 intersection-bound-covariant-return
//! expect: none
//! verdict: javac 25.0.5 accept h=b0c98a12b12b817c
interface A1 { String f(); } interface B1 { Object f(); } class C<T extends B1 & A1> { void m(T x) { String s = x.f(); } }
