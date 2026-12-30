//! expect: none
//! verdict: javac 27.0.1.1 accept h=465f87d2fc2c719a
class A {
    int plain = 42;
    int max = 2147483647;
    int hex = 0xFFFFFFFF;
    int binary = 0b11111111111111111111111111111111;
    long wide = 0xFFFFFFFFFFFFFFFFL;
}
