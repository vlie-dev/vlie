//! tests: J32003 non-closeable-or-unresolved-method
//! xlint: try
//! verdict: javac 27.0.1.1 reject h=c11a08c7332a2165 compiler.err.prob.found.req(compiler.misc.try.not.applicable.to.type,-)@10:20 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@13:14
class NonCloseable {
    static class Plain {
        void close() {}
    }

    void run() {
        try (Plain p = new Plain()) {
            p.close();
        }
        try (Missing r = null) {
        //~^ J06007
            (r).close();
        }
    }
}
