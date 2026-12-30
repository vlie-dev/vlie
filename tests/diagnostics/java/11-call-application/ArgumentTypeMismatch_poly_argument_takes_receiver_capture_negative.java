//! tests: J11003 poly-argument-takes-receiver-capture
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8a9bca93bd843aa4
import java.util.List;
import java.util.concurrent.CompletableFuture;

class Completion {
    static <T> T nullRef() {
        return null;
    }

    static <T> List<T> none() {
        return null;
    }

    void complete(CompletableFuture<?> future) {
        future.complete(nullRef());
    }

    void add(List<? super Integer> numbers, List<List<?>> nested) {
        numbers.add(nullRef());
        nested.add(none());
    }
}
