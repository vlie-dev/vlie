//! tests: J11005 inferred-candidate-beside-other-arity
//! verdict: javac 27.0.1.1 reject h=ecdd5b2677773b55 compiler.err.cant.apply.symbol(compiler.misc.infer.arg.length.mismatch,kindname.method)@14:9
// javac's compact form sets aside the candidates that fail the plain count
// check, but a generic one that fails its inference by the count stays, so
// it is reported alone.
class Overloads {
    <T> void m(T a) {
    }

    void m(int a, int b, int c) {
    }

    void use() {
        m("a", "b");
//~^ J11005 inferred-candidate-beside-other-arity
    }
}
