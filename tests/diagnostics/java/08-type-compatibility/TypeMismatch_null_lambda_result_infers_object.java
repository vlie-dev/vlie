//! tests: J08001 null-lambda-result
//! verdict: javac 27.0.1.1 reject h=57836f52591bf3b7 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:25
import java.util.function.Supplier;

class Use {
    static <T> T get(Supplier<T> supplier) {
        return supplier.get();
    }

    void m() {
        var value = get(() -> null);
        Thread thread = value;
//                      ^ J08001 null-lambda-result
        Thread targeted = get(() -> null);
    }
}
