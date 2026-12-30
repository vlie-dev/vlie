//! tests: J23003 unresolved-callee
//! tests: J23006 unresolved-callee
//! verdict: javac 27.0.1.1 reject h=fb4c145adcc0f1f8 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@6:15 compiler.err.except.never.thrown.in.try@7:9 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@12:13 compiler.warn.unreachable.catch@14:11
class T {
    void f() {
        try { missing(); } //~ J06005
        catch (java.io.IOException e) {}
    }
    void g(boolean b) {
        try {
            if (b) throw new java.io.FileNotFoundException();
            missing(); //~ J06005
        } catch (java.io.FileNotFoundException e) {
        } catch (java.io.IOException e) {}
    }
}
