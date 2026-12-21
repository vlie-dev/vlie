//! tests: J11001 empty-varargs
//! expect: none
//! verdict: javac 25.0.5 accept h=176c381a3c670603
class T { static int sum(int... xs) { return 0; } void f() { sum(); } }
