//! verdict: javac 27.0.1.1 reject h=d714b9bd18589a5b compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@4:21 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@6:20 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@8:19 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@10:21 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@12:21 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@14:19
class P {
    void f(byte b, short s, char c) {
        byte b1 = b + b;
//                ^^^^^ J08002 promoted-operand
        short s1 = -s;
//                 ^^ J08002 promoted-operand
        char c1 = ~c;
//                ^^ J08002 promoted-operand
        byte b2 = b << 1;
//                ^^^^^^ J08002 promoted-operand
        byte b3 = b & b;
//                ^^^^^ J08002 promoted-operand
        byte b4 = +b;
//                ^^ J08002 promoted-operand
    }
}
