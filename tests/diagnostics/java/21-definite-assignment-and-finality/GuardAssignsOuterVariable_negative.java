//! tests: J21008 guard-assigns-own-lambda-local
//! expect: none
//! verdict: javac 27.0.1.1 accept h=30a39c5737b6d135
import java.util.function.IntSupplier;
class T {
    void a(Object o) {
        switch (o) {
            case String s when ((IntSupplier) () -> { int q; q = 1; return q; }).getAsInt() > 0: break;
            default: break;
        }
    }
}
