//! tests: J08001 same-wildcard-argument-inference
//! expect: none
//! verdict: javac 25.0.5 accept h=2a3224759fa21f63
class A { static class R<T> {} static <T> T c(T a, T b) { return a; } static void m(R<? super String> r) { r = c(r, r); } }
