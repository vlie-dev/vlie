//! tests: J05004 sequential-same-label
//! expect: none
//! verdict: javac 25.0.5 accept h=cfaed2cf72fb7c4e
class Foo {
    void f() {
        loop: for (;;) { break loop; }
        loop: for (;;) { break loop; }
    }
}
