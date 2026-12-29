//! tests: J23001 throws-variable-from-a-lambda-body
//! verdict: javac 27.0.1.1 reject h=d7e8e58e462d9dd0 compiler.err.unreported.exception.need.to.catch.or.throw@13:13 compiler.err.unreported.exception.need.to.catch.or.throw@17:13 compiler.err.unreported.exception.need.to.catch.or.throw@21:13
import java.io.IOException;

class T {
    interface Body<R, E extends Exception> { R run() throws E; }

    static <R, E extends Exception> R call(Body<R, E> b) throws E { return b.run(); }

    static String io() throws IOException { return ""; }

    void thrown() {
        call(() -> { throw new IOException(); }); //~ J23001 throws-variable-from-a-lambda-body
    }

    void called() {
        call(() -> io()); //~ J23001 throws-variable-from-a-lambda-body
    }

    void referenced() {
        call(T::io); //~ J23001 throws-variable-from-a-lambda-body
    }
}
