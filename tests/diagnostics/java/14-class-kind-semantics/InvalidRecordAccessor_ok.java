//! tests: J14013 matching-public-accessor
//! expect: none
//! verdict: javac 27.0.1.1 accept h=51faad03e87c42c2
record R(int x) { public int x() { return x; } }
