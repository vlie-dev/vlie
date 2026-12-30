//! verdict: javac 27.0.1.1 reject h=39d257075b23606f compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@18:26 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@20:26 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@22:27 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@24:24 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@26:24 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@28:23 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@30:24 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@32:22
// JLS 15.25.2 Table 15.25-B, JLS 15.25.3, and JLS 5.6.2: fitting int constants
// keep the narrower byte/short/char conditional type; non-fitting constants,
// mixed char+byte/short, arithmetic, shifts, and bitwise xor promote.
class NumericConditionalsAndPromotion {
    void valid(boolean cond, byte b0, short s0, char c0, int x) {
        byte b1 = cond ? b0 : 0;
        byte b2 = cond ? b0 : 127;
        short s1 = cond ? b0 : s0;
        char c1 = cond ? c0 : 65;
        Integer n1 = cond ? 0 : null;
        double d1 = 0.0 + x;
        long l1 = 1L + x;
        if (b1 + b2 + s1 + c1 + d1 + l1 < 0 && n1 != null) {}
    }

    void lossy(boolean cond, byte b0, short s0, char c0, int x, long l0) {
        byte bad1 = cond ? b0 : 128;
                 // ^ J08002 promoted-operand
        byte bad2 = cond ? b0 : c0;
                 // ^ J08002 promoted-operand
        short bad3 = cond ? s0 : c0;
                  // ^ J08002 promoted-operand
        byte bad4 = b0 + b0;
                 // ^ J08002 promoted-operand
        byte bad5 = b0 << 1;
                 // ^ J08002 promoted-operand
        int bad6 = 0L + x;
                // ^ J08002 promoted-operand
        int bad7 = 0.0 + x;
                // ^ J08002 promoted-operand
        int bad8 = 0 ^ l0;
                // ^ J08002 promoted-operand
        if (bad1 + bad2 + bad3 + bad4 + bad5 + bad6 + bad7 + bad8 < 0) {}
    }
}
