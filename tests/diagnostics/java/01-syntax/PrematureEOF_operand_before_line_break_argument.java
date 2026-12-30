//! tests: J01053 operand-before-line-break
//! at: J01053@8:1
//! varies: an argument after a comma
//! verdict: javac 27.0.1.1 reject h=11e1496051c6cf1e compiler.err.premature.eof@8:1
class Main {
    int run(int x) {
        run(1,
