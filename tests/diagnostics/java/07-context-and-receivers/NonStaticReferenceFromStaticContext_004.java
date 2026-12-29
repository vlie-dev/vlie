//! verdict: javac 27.0.1.1 reject h=c3f37e61cb9f38ba compiler.err.non-static.cant.be.ref(-,kindname.variable)@6:29 compiler.err.non-static.cant.be.ref(-,kindname.method)@8:23 compiler.err.non-static.cant.be.ref(-,kindname.variable)@11:40
class Outer {
    int n;
    void m() {}
    static class Nested {
        int read() { return n; }
//                          ^ J07001 instance-field-in-static-nested-class
        void call() { m(); }
//                    ^^^ J07001 instance-method-in-static-nested-class
    }
    static int viaType() { return Outer.n; }
//                                ^^^^^^^ J07001 instance-field-through-type-name
}
