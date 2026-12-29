//! tests: J08001 char-constant-out-of-range-for-byte
//! verdict: javac 27.0.1.1 reject h=8691560d0844cedb compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@9:21 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@11:25 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@13:21
// A `char` constant that the `byte` can't hold, and a `char` that isn't
// constant, neither narrow nor box to `Byte` (JLS 5.2).
class Encoder {
    static final char WIDE = 'ÿ';

    void m(char c) {
        Byte wide = WIDE;
        //~^ J08001 char-constant-out-of-range-for-byte
        Byte variable = c;
        //~^ J08001 char-constant-out-of-range-for-byte
        Short big = '￿';
        //~^ J08001 char-constant-out-of-range-for-byte
    }
}
