//! tests: J05005 try-resource-out-of-scope
//! expect: none
//! verdict: javac 27.0.1.1 accept h=54a11ac4da285f0e
import java.io.IOException;

class Resources {
    void inFinally() throws Exception {
        try (AutoCloseable r = () -> { }) {
        } finally {
            Object r = new Object();
        }
    }

    void inCatch() throws Exception {
        try (AutoCloseable x = () -> { }) {
        } catch (IOException x) {
        } catch (Exception e) {
            int x = 1;
        }
    }

    void afterStatement() throws Exception {
        try (AutoCloseable v = () -> { }) {
        }
        int v = 3;
    }
}
