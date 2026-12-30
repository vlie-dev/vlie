//! tests: J08001 same-wildcard-argument-inference
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2a3224759fa21f63
class A { static class R<T> {} static <T> T c(T a, T b) { return a; } static void m(R<? super String> r) { r = c(r, r); } }
