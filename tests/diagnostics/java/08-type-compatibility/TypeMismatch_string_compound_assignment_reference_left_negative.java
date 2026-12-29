//! tests: J08001 string-compound-assignment-reference-left
//! expect: none
//! verdict: javac 25.0.5 accept h=99885410aeff4a58
class A { void m(Object o, CharSequence c) { o += ""; c += ""; } }
