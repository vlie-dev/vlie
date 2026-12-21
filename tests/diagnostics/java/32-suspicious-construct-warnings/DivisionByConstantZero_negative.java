//! tests: J32002 floating-or-non-constant-divisor
//! expect: none
//! xlint: divzero
//! verdict: javac 25.0.5 accept h=c3fb422f7a027513
class Maths {
    void run(int x, double d, int zero) {
        d = d / 0;
        x = 0 / x;
        x = x / zero;
        x = x / 2;
    }
}
