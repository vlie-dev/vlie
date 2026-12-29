//! tests: J08001 lambda-for-a-bare-type-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6d4f80cf0f2a8dee
import static java.util.Collections.singleton;

import java.util.Set;
import java.util.concurrent.Callable;
import java.util.function.Supplier;

class Tasks {
    static <T> T same(T value) {
        return value;
    }

    static void collect() {
        Set<Callable<String>> tasks = singleton(() -> "invokeAny");
        Supplier<Integer> one = same(() -> 1);
        Runnable reference = same(Tasks::collect);
    }
}
