//! expect: none
//! verdict: javac 27.0.1.1 accept h=a28798a266a9c1ca
class F { F(int i) {} private int h() { return 1; } class S extends F { S() { super(1); } class T extends F { T() { super(h()); } } } }
