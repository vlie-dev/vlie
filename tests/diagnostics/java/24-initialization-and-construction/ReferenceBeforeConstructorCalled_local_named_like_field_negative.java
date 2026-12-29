//! tests: J24002 local-named-like-field
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9cd58e3a91cdf876
class Base {
    Base(Object seed) {}
}

class Built extends Base {
    int count;

    static int shared() {
        return 0;
    }

    static class Nested {}

    Built(int count) {
        int copy = count + shared();
        Object made = new Nested();
        super(null);
    }

    Built(long n) {
        int count = 1;
        int copy = count;
        super(count);
    }
}
