//! tests: J23001 precise-rethrow-after-earlier-catch
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2dd356088954030e
// A rethrown catch parameter throws no exception that a catch clause to the
// left of its own catches (JLS 11.2.2): the `IOException` the try block
// throws goes to the first clause, so `throw t` throws nothing checked.
import java.io.IOException;
import java.io.UncheckedIOException;

class Transfer {
    static void copy() throws IOException {
    }

    void run() {
        try {
            copy();
        } catch (IOException e) {
            throw new UncheckedIOException(e);
        } catch (Throwable t) {
            throw t;
        }
    }
}
