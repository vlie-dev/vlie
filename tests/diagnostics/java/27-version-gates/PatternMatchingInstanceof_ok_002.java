//! expect: none
//! verdict: javac 27.0.1.1 accept h=58bcd214ba473c99
class T { void f(Object o) { if (o instanceof Integer i && i > 0) {} } }
