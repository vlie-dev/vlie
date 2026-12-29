//! tests: J11002 throwing-switch-lambda
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b3992b7b1c9a803d
import java.util.function.Function;
import java.util.function.Supplier;

class Use {
    <T extends Integer> T get(Supplier<T> task) { return task.get(); }
    <T extends Integer> T get(Function<Integer, T> task) { return task.apply(1); }

    int run(int i) {
        return get(() -> {
            switch (i) {
                case 0:
                case 2:
                    throw new IllegalStateException();
                default:
                    throw new IllegalArgumentException();
            }
        });
    }
}
