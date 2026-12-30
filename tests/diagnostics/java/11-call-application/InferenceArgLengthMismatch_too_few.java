//! tests: J11005 inferred-type-arguments-too-few-arguments
//! verdict: javac 27.0.1.1 reject h=52e59cbfd20ade68 compiler.err.cant.apply.symbol(compiler.misc.infer.arg.length.mismatch,kindname.method)@10:14
// A call through a receiver of a generic method passes fewer arguments than
// it declares and leaves its type argument to inference.
class Receiver {
    <T> void m(T a, T b) {
    }

    void use(Receiver other) {
        other.m("a");
//~^ J11005 inferred-type-arguments-too-few-arguments
    }
}
