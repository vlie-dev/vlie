//! tests: J08009 lambda-argument-meets-its-candidate
//! expect: none
//! verdict: javac 27.0.1.1 accept h=849ede6796f444d5
import java.util.concurrent.ExecutorService;
import java.util.function.Consumer;

class Calls {
    interface Namer {
        String name(String x);
    }

    static void name(Namer namer) {}

    static void either(Namer namer) {}

    static void either(Consumer<String> consumer) {}

    void run(ExecutorService executor) {
        name(x -> { throw new IllegalStateException(x); });
        name(x -> {
            while (true) {
            }
        });
        name(x -> { return x; });
        either(x -> { });
        either(x -> x);
        executor.submit(() -> { });
        executor.submit(() -> "done");
    }
}
