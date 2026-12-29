//! tests: J08026 lone-candidate-argument-matches
//! expect: none
//! verdict: javac 27.0.1.1 accept h=202ca32a20096aef
import java.util.function.Consumer;
import java.util.function.Function;

class Tasks {
    Tasks(Runnable task) {
    }

    static void run(Runnable task) {
    }

    static void map(Function<String, String> f) {
    }

    static void take(Runnable task) {
    }

    static void take(Consumer<String> sink) {
    }

    void use() {
        run(() -> {});
        map(s -> s);
        map((String s) -> s);
        take(s -> {});
        take(() -> {});
        new Tasks(() -> {});
        new Tasks(() -> {}) {
        };
    }
}
