//! tests: J05004 sequential-same-label
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cfaed2cf72fb7c4e
class Foo {
    void f() {
        loop: for (;;) { break loop; }
        loop: for (;;) { break loop; }
    }
}
