//! verdict: javac 27.0.1.1 reject h=7e8c248292eeee7a compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@11:18 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@13:19 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@15:18
class LiteralNarrowing {
    void fits() {
        byte b = 1;
        short s = 100;
        char c = 65;
        byte negB = -1;
    }

    void doesNotFit() {
        byte b = 1000;
              // ^^^^ J08002 constant-out-of-range
        short s = 100000;
               // ^^^^^^ J08002 constant-out-of-range
        char c = -1;
              // ^^ J08002 constant-out-of-range
    }
}
