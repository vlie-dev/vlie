//! tests: J11001 empty-varargs
//! expect: none
//! verdict: javac 27.0.1.1 accept h=176c381a3c670603
class T { static int sum(int... xs) { return 0; } void f() { sum(); } }
