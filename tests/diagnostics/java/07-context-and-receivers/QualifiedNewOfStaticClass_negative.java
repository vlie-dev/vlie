//! tests: J07004 inner-member-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f5e935ea8f0122f6
class Outer { class Node {} Outer o; void f() { o.new Node(); } }
