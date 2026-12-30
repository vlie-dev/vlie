//! tests: J01053 operand-before-line-break
//! at: J01053@8:1
//! varies: a condition
//! verdict: javac 27.0.1.1 reject h=d5331cff9871a729 compiler.err.premature.eof@8:1
class Main {
    int run(int x) {
        while (
