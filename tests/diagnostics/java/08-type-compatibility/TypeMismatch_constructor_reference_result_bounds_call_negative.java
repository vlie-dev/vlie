//! tests: J08001 constructor-reference-result-bounds-call-types
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e405be3860e54bb4
// The created class is what the enclosing call infers, so the results fit
// their targets, and a raw generic class whose type arguments the function
// type's parameters don't give stays for the target to decide.
import java.util.ArrayList;
import java.util.List;
import java.util.TreeMap;
import java.util.function.Function;
import java.util.stream.Collectors;
import java.util.stream.IntStream;
import java.util.stream.Stream;

class Timer {
    Timer(int ticks) { }

    Timer(long nanos) { }
}

class Box<T extends Comparable<T>> {
    Box(T value) { }
}

class ConstructorReferenceTypes {
    static <T, R> List<R> map(List<T> in, Function<? super T, ? extends R> f) { return null; }

    void m(List<Integer> ints) {
        List<Timer> timers = IntStream.range(0, 3).mapToObj(Timer::new).collect(Collectors.toList());
        List<Timer> mapped = map(ints, Timer::new);
        Stream<Box<String>> boxes = Stream.of("a").map(Box::new);
        ArrayList<String> collected = Stream.of("a").collect(Collectors.toCollection(ArrayList::new));
        TreeMap<String, Integer> sorted =
            Stream.of("a").collect(Collectors.toMap(s -> s, s -> 1, (a, b) -> a, TreeMap::new));
    }
}
