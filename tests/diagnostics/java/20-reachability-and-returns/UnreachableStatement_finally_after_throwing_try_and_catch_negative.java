//! tests: J20001 finally-after-throwing-try-and-catch
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4eec7fa56f2a2245
import java.io.Closeable;
import java.io.IOException;

class Closer {
    static RuntimeException rethrow(Throwable e) {
        return new RuntimeException(e);
    }

    static void run(Closeable closer) {
        IOException exception = new IOException();
        try {
            try {
                throw exception;
            } catch (Throwable e) {
                throw rethrow(e);
            } finally {
                closer.close();
            }
        } catch (Throwable caught) {
            System.out.println(caught);
        }
        System.out.println("after");
    }
}
