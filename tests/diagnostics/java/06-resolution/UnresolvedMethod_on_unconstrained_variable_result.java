//! tests: J06005 method-missing-on-unconstrained-variable-result
//! verdict: javac 27.0.1.1 reject h=53d1c36716069c6b compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@7:15
class T {
    static <X> X make() { return null; }

    void f() {
        make().foo(); //~ J06005 method-missing-on-unconstrained-variable-result
    }
}
