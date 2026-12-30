//! tests: J10002 upper-bounds-with-a-glb
//! expect: none
//! verdict: javac 27.0.1.1 accept h=254819e876433ba6
import java.io.Serializable;
import java.util.List;

class Sinks {
    <S> void both(List<? super S> first, List<? super S> second) {}

    <S extends Number> void bounded(List<? super S> sink) {}

    void run(
            List<Number> numbers,
            List<Integer> ints,
            List<Comparable<Integer>> comparables,
            List<Serializable> serializables,
            List<Object> objects) {
        both(numbers, ints);
        both(ints, comparables);
        both(serializables, ints);
        both(objects, ints);
        bounded(numbers);
        bounded(serializables);
    }
}
