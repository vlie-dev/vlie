//! tests: J11001 constructor-type-arguments-wrong-count
//! verdict: javac 27.0.1.1 reject h=3570948afd31b5d0 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@11:16
// Written constructor type arguments leave nothing to infer, so a creation
// with the wrong argument count is the plain count mismatch, as javac's
// `arg.length.mismatch` reads it.
class Pair {
    <T> Pair(T first) {
    }

    static Pair make() {
        return new <String>Pair("a", "b");
//~^ J11001 constructor-type-arguments-wrong-count
    }
}
