//! tests: J07004 inner-member-class
//! expect: none
//! verdict: javac 25.0.5 accept h=f5e935ea8f0122f6
class Outer { class Node {} Outer o; void f() { o.new Node(); } }
