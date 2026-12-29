//! verdict: javac 27.0.1.1 reject h=0cd8137d3b9b31ab compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@4:22
class P {
    void f() {
        byte b = 100 + 100;
//               ^^^^^^^^^ J08002 constant-expression-out-of-range
    }
}
