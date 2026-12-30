//! tests: J20004 malformed-return-operand
//! at: J01053@7:15
//! varies: the file ends where the operand belongs
//! verdict: javac 27.0.1.1 reject h=a4a6ca22f139f9ad compiler.err.premature.eof@7:15
class Main {
    int run() {
        return