//! tests: J08048 block-with-conditional
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d84fed5ccb30cb0b
import java.util.function.IntSupplier;

class LambdaConditionalBodyForVoidValid {
    void f(boolean c) {
        Runnable r = () -> {
            int x = c ? 1 : 2;
        };
        IntSupplier s = () -> c ? 1 : 2;
    }
}
