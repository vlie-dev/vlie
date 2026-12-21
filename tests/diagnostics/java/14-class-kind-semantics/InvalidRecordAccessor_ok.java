//! tests: J14013 matching-public-accessor
//! expect: none
//! verdict: javac 25.0.5 accept h=51faad03e87c42c2
record R(int x) { public int x() { return x; } }
