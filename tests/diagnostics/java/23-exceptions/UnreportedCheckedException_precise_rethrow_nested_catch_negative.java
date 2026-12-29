//! tests: J23001 precise-rethrow-past-nested-catch
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2a3124fe6150209c
// A rethrown catch parameter throws only what its try block can throw
// (JLS 11.2.2), and a nested try in that block throws none of what its own
// catches catch: the `IOException` of `transferTo`, and of a try-with-
// resources' body, is caught inside, so `throw e` throws nothing checked.
import java.io.IOException;
import java.io.OutputStream;
import java.io.UncheckedIOException;
import java.util.List;

class Buffers {
    interface Buffer extends AutoCloseable {
        void transferTo(OutputStream out) throws IOException;

        void close();
    }

    static class Sink implements AutoCloseable {
        OutputStream stream() { return null; }

        Buffer finish() { return null; }

        public void close() { }
    }

    Buffer join(List<Buffer> buffers) {
        try {
            try (Sink sink = new Sink()) {
                for (Buffer buffer : buffers) {
                    buffer.transferTo(sink.stream());
                }
                return sink.finish();
            } catch (IOException e) {
                throw new UncheckedIOException(e);
            }
        } catch (Throwable e) {
            for (Buffer buffer : buffers) {
                buffer.close();
            }
            throw e;
        }
    }
}
