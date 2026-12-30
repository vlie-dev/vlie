//! tests: J01053 operand-before-line-break
//! at: J01053@8:1
//! varies: an operator's right operand
//! verdict: javac 27.0.1.1 reject h=7a80575fc910ad49 compiler.err.premature.eof@8:1
class Main {
    int run(int x) {
        x = 1 +
