//! tests: J20005 malformed-return-operand
//! at: J01053@8:1
//! varies: the file ends on the line after the `return`
//! verdict: javac 27.0.1.1 reject h=3174013bb5f63bd3 compiler.err.premature.eof@8:1
class Main {
    void run() {
        return
