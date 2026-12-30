//! tests: J11011 explicit-type-argument-outside-bound-of-another-arity
//! verdict: javac 27.0.1.1 reject h=d3f246ba035d360d compiler.err.cant.apply.symbol.noargs(compiler.misc.explicit.param.do.not.conform.to.bounds,kindname.method)@11:13
// javac checks a generic method's explicit type arguments against its
// bounds before its arguments and their number (JLS 15.12.2.1), so the lone
// `store`, which takes two arguments, fails by its bound, not its arity.
class Store {
    <X extends Number> void store(X value, int slot) {
    }

    void use() {
        this.<String>store("x");
//~^ J11011 explicit-type-argument-outside-bound-of-another-arity
    }
}
