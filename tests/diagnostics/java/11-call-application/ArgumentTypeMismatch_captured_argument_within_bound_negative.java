//! tests: J11003 captured-argument-within-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=944e73ba6acd2561
// A captured argument still meets a parameter its bounds satisfy: a wildcard
// parameter, a bound the capture's upper bound is a subtype of, and a
// generic method that infers from it.
import java.util.ArrayList;
import java.util.Collection;
import java.util.List;

class CapturedWithinBound {
    static class Box<T> {
        void put(Box<? extends T> other) {}
    }

    static <T> void copy(List<? super T> to, List<? extends T> from) {}

    void use(List<?> any, List<? extends Number> numbers, Box<Number> box,
             Box<? extends Integer> ints, Collection<? super Integer> sink) {
        List<Object> objects = new ArrayList<>();
        objects.addAll(any);
        objects.addAll(numbers);
        any.containsAll(any);
        any.equals(any);
        box.put(ints);
        copy(objects, numbers);
        sink.addAll(List.of(1, 2));
        numbers.removeAll(any);
    }
}
