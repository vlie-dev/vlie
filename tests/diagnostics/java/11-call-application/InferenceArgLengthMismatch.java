//! tests: J11005 inferred-type-arguments-too-many-arguments
//! verdict: javac 27.0.1.1 reject h=8488b5344aa80236 compiler.err.cant.apply.symbol(compiler.misc.infer.arg.length.mismatch,kindname.method)@11:9
// A generic method whose type arguments the call leaves to inference fails
// its inference by the argument count, as javac's
// `infer.arg.length.mismatch` reads it.
class Inferred {
    static <T> void m(T a) {
    }

    void use() {
        m("a", "b");
//~^ J11005 inferred-type-arguments-too-many-arguments
    }
}
