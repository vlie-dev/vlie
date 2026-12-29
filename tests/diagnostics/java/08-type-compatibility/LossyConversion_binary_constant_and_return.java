//! verdict: javac 27.0.1.1 reject h=b78b467a60386ff1 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@4:25 compiler.err.prob.found.req(compiler.misc.possible.loss.of.precision,-)@6:32
class LossyConversionBinary {
    void f() {
        byte b = Integer.MAX_VALUE;
//               ^ J08002 binary-constant-and-return
        int n = System.nanoTime();
//              ^ J08002 binary-constant-and-return
    }
}
