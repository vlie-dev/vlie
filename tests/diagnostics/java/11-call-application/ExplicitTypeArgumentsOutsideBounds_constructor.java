//! tests: J11011 constructor-type-argument-outside-bound
//! verdict: javac 27.0.1.1 reject h=75932e1cef013e2e compiler.err.cant.apply.symbol.noargs(compiler.misc.explicit.param.do.not.conform.to.bounds,kindname.constructor)@11:16
// A creation's constructor type arguments select among the constructors as
// a method call's do: the written `String` is outside `X`'s bound, so the
// constructor is no candidate whatever its argument.
class Gauge {
    <X extends Number> Gauge(X value) {
    }

    static Gauge make() {
        return new <String>Gauge("x");
//~^ J11011 constructor-type-argument-outside-bound
    }
}
