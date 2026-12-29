//! options: -Xdiags:verbose
//! verdict: javac 27.0.1.1 reject h=28c7f4bb44d7c02b compiler.err.cant.apply.symbol(compiler.misc.no.conforming.assignment.exists,kindname.method)@25:9 compiler.err.cant.apply.symbols(-,kindname.method)@27:9
// In javac's verbose form, an exact method reference whose method doesn't
// take the function type's parameters makes a lone candidate's invocation
// `cant.apply.symbol`, and an overload set's `cant.apply.symbols`, at the
// invocation (JLS 15.12.2.2).
class VerboseReferences {
    interface F {
        int apply(Integer i);
    }

    static class MRef {
        static int len(String s) {
            return 0;
        }
    }

    static void one(F f) {}

    static void over(F f) {}

    static void over(F f, int x) {}

    void run() {
        one(MRef::len);
        //~^ J11003 exact-method-ref-parameters-verbose
        over(MRef::len);
        //~^ J11002 exact-method-ref-parameters-verbose
    }
}
