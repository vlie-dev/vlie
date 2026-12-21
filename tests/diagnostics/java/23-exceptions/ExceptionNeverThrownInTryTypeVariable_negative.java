//! tests: J23003 type-variable-throws
//! expect: none
//! verdict: javac 25.0.5 accept h=f6f7f29da685f188
import java.io.IOException;

class T {
    static <E extends IOException> void f() throws E {}

    void a() {
        try {
            T.<IOException>f();
        } catch (IOException x) {
        }
    }

    void b() {
        try {
            f();
        } catch (IOException x) {
        }
    }
}
