//! verdict: javac 25.0.5 reject h=bf5b4b808b2cea54 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@10:10
class Container {
    int size() { return 0; }
    boolean isEmpty() { return true; }
}

class UnresolvedMethod_002 {
    void test() {
        Container c = new Container();
        c.clear();
     // ^^^^^^^^^ J06005 method-missing-on-source-type
    }
}
