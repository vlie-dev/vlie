//! tests: J11011 explicit-type-argument-outside-bound
//! verdict: javac 27.0.1.1 reject h=d1fd2f20417d164d compiler.err.cant.apply.symbol.noargs(compiler.misc.explicit.param.do.not.conform.to.bounds,kindname.method)@11:13
class Measures {
    <X extends Number> void record() {
    }

    <X extends Number> void store(X value) {
    }

    void use() {
        this.<String>record();
//~^ J11011 explicit-type-argument-outside-bound
    }
}
