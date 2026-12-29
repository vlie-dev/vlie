//! tests: J23001 lambda-body-outside-function-type-throws
//! verdict: javac 27.0.1.1 reject h=b9c107c12aa1a3db compiler.err.unreported.exception.need.to.catch.or.throw@9:30 compiler.err.unreported.exception.need.to.catch.or.throw@10:30
import java.io.IOException;

class T {
    static void io() throws IOException { }

    void f() throws IOException {
        Runnable r = () -> io(); //~ J23001 lambda-body-outside-function-type-throws
        Runnable s = () -> { throw new IOException(); }; //~ J23001 lambda-body-outside-function-type-throws
    }
}
