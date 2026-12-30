//! tests: J10003 subtype-of-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=fd5f0701a82c5d0f
class Base {} class Sub extends Base {} class T { <U extends Base> void keep(U u) {} void f(Sub s) { keep(s); } }
