//! tests: J02017 below-release-17
//! release: 16
//! expect: none
//! verdict: javac 25.0.5 accept h=12fc746f244f6e56
strictfp class Calc {
    strictfp double half(double x) {
        return x / 2;
    }
}
