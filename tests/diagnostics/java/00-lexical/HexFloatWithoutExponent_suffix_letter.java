//! tests: J00021 hex-fraction-ending-in-float-suffix
//! verdict: javac 27.0.1.1 reject h=f7fd6d8116c2dca0 compiler.err.malformed.fp.lit@4:22 compiler.err.malformed.fp.lit@6:26
class A {
    double noDigit = 0x1.;
                  // ^ J00021 hex-fraction-ending-in-float-suffix
    double letterDigit = 0x1.5f;
                      // ^ J00021 hex-fraction-ending-in-float-suffix
}
