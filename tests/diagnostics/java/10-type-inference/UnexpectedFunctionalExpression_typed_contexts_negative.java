//! tests: J10005 functional-expressions-with-a-target
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6460ff6aeefe45d7
import java.util.function.IntSupplier;

class Pipeline {
    static int size() {
        return 1;
    }

    IntSupplier field = Pipeline::size;

    void build(boolean flag) {
        Runnable a = () -> {};
        Runnable b = (() -> {});
        Object c = (Runnable) () -> {};
        IntSupplier d = flag ? Pipeline::size : () -> 2;
        int e = ((IntSupplier) Pipeline::size).getAsInt();
        take(() -> {});
    }

    void take(Runnable r) {
    }
}
