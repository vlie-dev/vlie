//! tests: J05012 array-and-varargs-of-other-types
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2aead6c20bf98baa
class Buffers {
    void fill(int[] values) {}
    void fill(long... values) {}

    void copy(int[] from, int... to) {}
    void copy(int... from) {}
}
