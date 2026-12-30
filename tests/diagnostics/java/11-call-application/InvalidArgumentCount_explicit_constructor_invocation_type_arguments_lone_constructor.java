//! verdict: javac 27.0.1.1 reject h=5efe0c6d5891276d compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@7:9
// `<String>this("a", "b")` writes the type argument of the class's lone
// constructor `<T> D(T a)`, so it infers nothing, and the argument count
// rejects it plainly, as javac's `arg.length.mismatch` does.
class D {
    <T> D(T a) {
        <String>this("a", "b");
        //~^ J11001 explicit-constructor-invocation-type-arguments-lone-constructor
    }
}
