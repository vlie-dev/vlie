//! tests: J20001 non-constant-loop-condition
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7c9f6e4fcfa29892
class U {
    void f(boolean x) {
        while (x || true) {}
        int a = 1;
    }

    void g(boolean x) {
        while (x && false) {}
        int b = 1;
    }
}
