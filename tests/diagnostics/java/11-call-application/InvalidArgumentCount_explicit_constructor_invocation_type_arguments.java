//! tests: J11001 explicit-constructor-invocation-type-arguments-wrong-count
//! verdict: javac 27.0.1.1 reject h=d4fb1676da29ee3e compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@14:9
// Written constructor type arguments leave nothing to infer, so an explicit
// constructor invocation with the wrong argument count is the plain count
// mismatch, as a creation's is: `<String>super(..)` invokes a constructor,
// not a method.
class P1 {
    <T> P1(T first) {
    }
}

class Q extends P1 {
    Q() {
        <String>super("a", "b");
//~^ J11001 explicit-constructor-invocation-type-arguments-wrong-count
    }
}
