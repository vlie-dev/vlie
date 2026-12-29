//! tests: J10007 returns-of-nested-bodies
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b4b4540e909236bb
import java.util.function.Function;
import java.util.function.Supplier;

class Mapper {
    static void apply(Function<String, Supplier<String>> f) {
    }

    void use() {
        apply(x -> {
            Runnable log = () -> {
                return;
            };
            Object task = new Object() {
                void skip() {
                    return;
                }
            };
            return () -> x;
        });
    }
}
