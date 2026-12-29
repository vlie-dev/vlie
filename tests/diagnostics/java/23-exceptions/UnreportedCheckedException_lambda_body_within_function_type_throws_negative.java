//! tests: J23001 lambda-body-within-function-type-throws
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6a06f179830a12e9
import java.io.IOException;
import java.util.concurrent.Callable;

class T {
    interface IoAction { void run() throws IOException; }

    static void io() throws IOException { }

    void f() {
        Callable<String> c = () -> { io(); return ""; };
        IoAction a = () -> io();
        Runnable r = () -> {
            try {
                io();
            } catch (IOException e) {
                throw new IllegalStateException(e);
            }
        };
    }
}
