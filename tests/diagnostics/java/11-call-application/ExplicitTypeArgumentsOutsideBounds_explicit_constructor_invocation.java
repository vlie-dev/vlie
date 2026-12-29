//! tests: J11011 explicit-constructor-invocation-type-argument-outside-bound
//! verdict: javac 27.0.1.1 reject h=2218632264ec120b compiler.err.cant.apply.symbol.noargs(compiler.misc.explicit.param.do.not.conform.to.bounds,kindname.constructor)@13:9
// An explicit constructor invocation's type arguments select among the
// constructors as a creation's do: the written `String` is outside `X`'s
// bound, so the superclass's only constructor is no candidate.
class Meter {
    <X extends Number> Meter(X value) {
    }
}

class Timer extends Meter {
    Timer() {
        <String>super("x");
//~^ J11011 explicit-constructor-invocation-type-argument-outside-bound
    }
}
