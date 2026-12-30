//! tests: J10001 anonymous-denotable-arguments
//! expect: none
//! verdict: javac 27.0.1.1 accept h=65d3845b004a90bd
import java.util.Comparator;
import java.util.List;
import java.util.function.Supplier;

class AnonymousDiamonds {
    static class Box<T> {
        Box() {}
        Box(T t) {}
    }

    abstract static class Bounded<T extends Number> {
        Bounded(T t) {}
    }

    static class Pair<A, B> {
        Pair(A a, B b) {}
    }

    void make(List<String> strings, List<? extends Number> numbers) {
        new Box<>("s") {};
        new Box<>(strings) {};
        Box<String> fromTarget = new Box<>() {};
        Box<List<?>> wildcardArgument = new Box<>() {};
        Box<? extends Number> wildcardTarget = new Box<>(1) {};
        Box<?> unboundedTarget = new Box<>() {};
        new Bounded<>(1) {};
        new Pair<>(1, "s") {};
        new Box<>(numbers.get(0)) {};
        Comparator<String> comparator = new Comparator<>() {
            public int compare(String x, String y) {
                return 0;
            }
        };
        Supplier<List<String>> supplier = new Supplier<>() {
            public List<String> get() {
                return strings;
            }
        };
    }
}
