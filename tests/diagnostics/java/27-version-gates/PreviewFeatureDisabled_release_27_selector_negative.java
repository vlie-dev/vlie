//! release: 27
//! preview: true
//! expect: none
//! tests: J27011 primitive-switch-selector-preview-enabled-release-27
//! verdict: javac 27.0.1.1 accept h=2087e3d6ad95effc
class T {
    void f(boolean b) {
        switch (b) {
            default -> {}
        }
    }
}
