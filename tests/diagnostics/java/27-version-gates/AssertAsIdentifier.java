//! tests: J27020 assert-as-field-name
//! verdict: javac 27.0.1.1 reject h=aa1f4961b6cc9cc1 compiler.err.assert.as.identifier@4:9
class Checks {
    int assert;
//      ^^^^^^ J27020 assert-as-field-name
}
