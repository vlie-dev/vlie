//! tests: J01053 operand-before-line-break
//! at: J01053@7:1
//! verdict: javac 27.0.1.1 reject h=053b68abb905be33 compiler.err.premature.eof@7:1
class Main {
    int run(int x) {
        return
