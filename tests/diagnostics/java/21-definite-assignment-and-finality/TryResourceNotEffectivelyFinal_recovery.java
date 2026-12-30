//! verdict: javac 27.0.1.1 reject h=83e7f523f2976a5b compiler.err.try.with.resources.expr.effectively.final.var@6:14 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@7:24
class Holder {
    AutoCloseable field;

    int open() throws Exception {
        try (field) { //~ J21010 after-the-report
            int size = ""; //~ J08001
        }
        return 0;
    }
}
