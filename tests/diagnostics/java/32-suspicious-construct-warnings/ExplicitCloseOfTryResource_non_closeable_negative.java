//! tests: J32003 non-closeable-or-unresolved-method
//! xlint: try
//! verdict: javac 27.0.1.1 reject h=a5a62d73a3c66e75 compiler.err.prob.found.req(compiler.misc.try.not.applicable.to.type,-)@10:20 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@14:14
class NonCloseable {
    static class Plain {
        void close() {}
    }

    void run() {
        try (Plain p = new Plain()) {
//                 ^ J08015
            p.close();
        }
        try (Missing r = null) {
        //~^ J06007
            (r).close();
        }
    }
}
