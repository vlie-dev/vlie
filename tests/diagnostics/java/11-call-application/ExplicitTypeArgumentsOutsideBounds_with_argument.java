//! tests: J11011 explicit-type-argument-outside-bound-with-argument
//! verdict: javac 27.0.1.1 reject h=83c6bd66fa557ce5 compiler.err.cant.apply.symbol.noargs(compiler.misc.explicit.param.do.not.conform.to.bounds,kindname.method)@11:13
// The written `String` is outside `X`'s bound, so `store` is no candidate
// whatever its argument, and javac reports the bound rather than inferring
// `X` from `"x"`.
class Measures {
    <X extends Number> void store(X value) {
    }

    void use() {
        this.<String>store("x");
//~^ J11011 explicit-type-argument-outside-bound-with-argument
    }
}
