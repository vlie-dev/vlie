//! release: 11
//! verdict: javac 27.0.1.1 reject h=1828f26ef1f8192f compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@5:9 compiler.warn.invalid.yield@5:9
class A {
    void f() {
        yield(1);
//~^ J27018 unqualified-yield-call-below-release-14
//~^^ J06005 method-missing-on-source-type
    }
}
