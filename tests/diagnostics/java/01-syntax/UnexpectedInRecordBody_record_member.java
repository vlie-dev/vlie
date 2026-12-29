//! tests: J01041 record-member
//! expect: none
//! verdict: javac 27.0.1.1 accept h=abb8d79f673276a4
record Near(int x) { int twice() { return x * 2; } }
