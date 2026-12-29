//! tests: J11005 generic-constructor-inferred-type-arguments
//! verdict: javac 27.0.1.1 reject h=a8ea1478dcd934b1 compiler.err.cant.apply.symbol(compiler.misc.infer.arg.length.mismatch,kindname.constructor)@11:16 compiler.err.cant.apply.symbol(compiler.misc.infer.arg.length.mismatch,kindname.constructor)@16:16 compiler.err.cant.apply.symbol(compiler.misc.infer.arg.length.mismatch,kindname.constructor)@24:9
// A generic constructor is inferred as a generic method is, so a creation,
// an anonymous class's creation and `super(..)` that pass it the wrong
// number of arguments fail its inference by the count.
class Holder {
    <T> Holder(T value) {
    }

    static Holder make() {
        return new Holder("a", "b");
//~^ J11005 generic-constructor-inferred-type-arguments
    }

    static Object anonymous() {
        return new Holder("a", "b") {
//~^ J11005 generic-constructor-inferred-type-arguments
        };
    }
}

class SubHolder extends Holder {
    SubHolder() {
        super("a", "b");
//~^ J11005 generic-constructor-inferred-type-arguments
    }
}
