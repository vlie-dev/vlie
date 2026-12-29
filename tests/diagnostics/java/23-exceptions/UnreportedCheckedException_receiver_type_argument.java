//! verdict: javac 27.0.1.1 reject h=2882595e13fa185b compiler.err.unreported.exception.need.to.catch.or.throw@11:18 compiler.err.unreported.exception.need.to.catch.or.throw@17:16 compiler.err.unreported.exception.need.to.catch.or.throw@19:17
import java.io.IOException;

class Closers {
    static class Generic<E extends Exception> {
        void close() throws E { }
    }

    static class Io extends Generic<IOException> {
        void again() {
            close();
            //~^ J23001 throws-of-a-receiver-type-argument
        }
    }

    void use(Generic<IOException> g, Io io) {
        g.close();
        //~^ J23001 throws-of-a-receiver-type-argument
        io.close();
        //~^ J23001 throws-of-a-receiver-type-argument
    }
}
