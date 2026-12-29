//! tests: J23003 caught-by-nested-try
//! verdict: javac 27.0.1.1 reject h=5c8de37b24bca057 compiler.err.except.never.thrown.in.try@16:11
// A nested try throws none of what its own catches catch (JLS 11.2.2), so
// an outer catch of only that type catches nothing; one of a subtype the
// nested catch misses, or one of what the nested catch throws, catches it.
import java.io.FileNotFoundException;
import java.io.IOException;

class Nested {
    void caught() {
        try {
            try {
                throw new IOException();
            } catch (IOException e) {
            }
        } catch (IOException e) {
//        ^ J23003 caught-by-nested-try
        }
    }

    void missed() throws Exception {
        try {
            try {
                throw new IOException();
            } catch (FileNotFoundException e) {
            }
        } catch (IOException e) {
            throw e;
        }
    }

    void rethrown() {
        try {
            try {
                throw new IOException();
            } catch (IOException e) {
                throw new FileNotFoundException();
            } finally {
            }
        } catch (FileNotFoundException e) {
            throw new RuntimeException(e);
        }
    }
}
