//! verdict: javac 27.0.1.1 reject h=835ccf93fd510f12 compiler.err.cant.apply.symbol(compiler.misc.infer.arg.length.mismatch,kindname.constructor)@8:9 compiler.err.cant.apply.symbol(compiler.misc.infer.arg.length.mismatch,kindname.constructor)@17:9
// `this("a", "b")` leaves the type argument of `<T> E(T a)` to inference,
// alone or beside a constructor of another arity the compact form sets
// aside, so inference fails by the argument count, as javac's
// `infer.arg.length.mismatch` does.
class E {
    <T> E(T a) {
        this("a", "b");
        //~^ J11005 constructor-delegation-leaves-type-arguments-to-inference
    }
}

class F {
    <T> F(T a) {}

    F(int a, int b, int c) {
        this("a", "b");
        //~^ J11005 constructor-delegation-leaves-type-arguments-to-inference
    }
}
