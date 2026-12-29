//! tests: J11006 subclass-more-specific
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ea16763bc1b3b1cb
class T { static void f(Object o) {} static void f(String s) {} void g() { f(null); } }
