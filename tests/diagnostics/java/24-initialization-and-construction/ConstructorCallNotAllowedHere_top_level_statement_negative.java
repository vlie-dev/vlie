//! tests: J24008 call-is-a-top-level-statement
//! expect: none
//! verdict: javac 27.0.1.1 accept h=36bdfa5311148eb0
class Guarded {
    Guarded(int n) {}

    Guarded(boolean flag) {
        int n = flag ? 1 : 0;
        this(n);
    }
}
