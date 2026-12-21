//! tests: J08012 widening-or-fitting-constant
//! expect: none
//! xlint: lossy-conversions
//! verdict: javac 25.0.5 accept h=0327b179b74ede29
class Sums {
    void run(byte b, int k, short s, long l) {
        b += 1;
        k *= 'c';
        s += s;
        l += k;
    }
}
