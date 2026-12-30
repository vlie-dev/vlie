//! tests: J23001 throws-variable-from-a-lambda-body-handled
//! expect: none
//! verdict: javac 27.0.1.1 accept h=51c55899136b8a68
import java.io.IOException;

class T {
    interface Body<R, E extends Exception> { R run() throws E; }

    static <R, E extends Exception> R call(Body<R, E> b) throws E { return b.run(); }

    static String io() throws IOException { return ""; }

    void quiet() {
        call(() -> 1);
        call(() -> { throw new IllegalStateException(); });
    }

    void declared() throws IOException {
        call(() -> io());
        call(T::io);
    }
}
