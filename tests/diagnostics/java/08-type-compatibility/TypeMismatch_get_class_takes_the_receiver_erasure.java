//! verdict: javac 27.0.1.1 reject h=3590256d584ca8e9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:61
import java.util.List;

class Probe<T> {
    void use(RuntimeException failure, List<String> names, Probe<T> other, int[] counts) {
        Class<? extends RuntimeException> exact = failure.getClass();
        Class<? extends Throwable> wider = failure.getClass();
        Class<? extends List> raw = names.getClass();
        Class<? extends Probe> self = getClass();
        Class<? extends Probe> qualified = other.getClass();
        Class<? extends int[]> array = counts.getClass();
        Class<? extends String> unrelated = failure.getClass();
//                                          ^ J08001 get-class-takes-the-receiver-erasure
    }
}
