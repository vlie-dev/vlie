//! verdict: javac 27.0.1.1 reject h=b2c7785392bb59bd compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@9:10
class UnresolvedMethodHelper {
    void realMethod(int x) {}
}

class UnresolvedMethod {
    void test() {
        UnresolvedMethodHelper h = new UnresolvedMethodHelper();
        h.fakeMethod(42);
     // ^^^^^^^^^^^^^^^^ J06005 method-missing-on-source-type
    }
}
