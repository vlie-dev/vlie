//! tests: J11011 anonymous-class-constructor-type-argument-outside-bound
//! verdict: javac 27.0.1.1 reject h=0ef470f9765f1681 compiler.err.cant.apply.symbol.noargs(compiler.misc.explicit.param.do.not.conform.to.bounds,kindname.constructor)@11:16
// An anonymous class's creation passes its constructor type arguments to
// the superclass's constructor, which they select as a plain creation's
// do: the written `String` is outside `X`'s bound.
class Gauge {
    <X extends Number> Gauge(X value) {
    }

    static Gauge make() {
        return new <String>Gauge("x") {};
//~^ J11011 anonymous-class-constructor-type-argument-outside-bound
    }
}
