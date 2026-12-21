//! expect: none
//! verdict: javac 25.0.5 accept h=58bcd214ba473c99
class T { void f(Object o) { if (o instanceof Integer i && i > 0) {} } }
