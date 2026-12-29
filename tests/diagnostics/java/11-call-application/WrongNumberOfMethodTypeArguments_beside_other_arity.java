//! tests: J11007 wrong-type-argument-count-beside-other-arity
//! verdict: javac 27.0.1.1 reject h=8054b538d1df9471 compiler.err.cant.apply.symbol.noargs(compiler.misc.wrong.number.type.args,kindname.method)@18:13 compiler.err.cant.apply.symbol.noargs(compiler.misc.wrong.number.type.args,kindname.method)@20:13
// javac checks the number of explicit type arguments before the number of
// arguments, so a generic method given another number of type arguments
// fails by that alone, and its compact form sets aside the candidates that
// fail by the argument count beside it.
class Counts {
    <T> void m(T a) {
    }

    <T, U> void m(T a, U b) {
    }

    <T> void p(T a) {
    }

    void use() {
        this.<String>m("a", "b");
//~^ J11007 wrong-type-argument-count-beside-other-arity
        this.<String, String>p();
//~^ J11007 wrong-type-argument-count-beside-other-arity
    }
}
