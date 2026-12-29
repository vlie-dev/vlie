//! tests: J08015 own-close-method
//! verdict: javac 27.0.1.1 reject h=a5dacddc0e6bdcb9 compiler.err.prob.found.req(compiler.misc.try.not.applicable.to.type,-)@16:20 compiler.err.prob.found.req(compiler.misc.try.not.applicable.to.type,-)@21:14
// A `close` method alone makes no resource: the class has to be an
// `AutoCloseable`.
class Session {
    static class Plain {
        void close() {}
    }

    interface Closing extends AutoCloseable {
        @Override
        void close();
    }

    void run(Closing closing) {
        try (Plain plain = new Plain()) {
//                 ^^^^^ J08015
            plain.close();
        }
        Plain shared = new Plain();
        try (shared; closing) {
//           ^^^^^^ J08015
            shared.close();
        }
    }
}
