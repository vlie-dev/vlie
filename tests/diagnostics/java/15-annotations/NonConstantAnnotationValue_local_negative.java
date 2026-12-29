//! tests: J15028 constant-local-in-body
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b22976e32cde4bf3
@interface A {
    int value();
}

@interface S {
    String value();
}

class Locals {
    static final int K = 3;

    void m() {
        final int one = 1;
        final String name = "n";
        @A(one) int x;
        @S(name) int y;
        @A(one + K) int z;
    }
}
