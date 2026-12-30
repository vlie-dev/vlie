//! tests: J00001 number-that-is-no-digit
//! verdict: javac 27.0.1.1 reject h=a49f018ee17dc437 compiler.err.illegal.char@4:16
class A {
    int half = ½;
            // ^ J00001 number-that-is-no-digit
}
