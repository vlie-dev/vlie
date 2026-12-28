//! release: 26
//! preview: true
//! expect: none
//! tests: J27011 primitive-switch-selector-preview-enabled-release-26
//! verdict: javac 26.0.2.1 accept h=1d1b5b31454a24ad
class T {
    void f(boolean b) {
        switch (b) {
            default -> {}
        }
    }
}
