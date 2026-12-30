//! tests: J23001 precise-rethrow-past-nested-catch
//! expect: none
//! verdict: javac 27.0.1.1 accept h=948503c8dc0e3f23
// JLS 11.2.2 & 11.2.3: when a nested try's catch parameter is precisely
// rethrown, the nested try contributes only the narrowed checked types it
// actually throws, not the catch parameter's broad declared type `Throwable`.
import java.io.IOException;

class NestedPreciseRethrow {
    void work() {}

    void workIo() throws IOException {}

    void nestedUncheckedRethrow() {
        try {
            try {
                work();
            } catch (Throwable inner) {
                throw inner;
            }
        } catch (Throwable outer) {
            throw outer;
        }
    }

    void nestedIoRethrow() throws IOException {
        try {
            try {
                workIo();
            } catch (Throwable inner) {
                throw inner;
            }
        } catch (Throwable outer) {
            throw outer;
        }
    }
}
