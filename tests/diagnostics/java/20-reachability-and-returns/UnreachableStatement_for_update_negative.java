//! tests: J20001 for-update
//! expect: none
//! verdict: javac 25.0.5 accept h=eebfd3354c027d3c
class T {
    void f() {
        for (int i = 0; i < 1; i++) { return; }
    }
}
