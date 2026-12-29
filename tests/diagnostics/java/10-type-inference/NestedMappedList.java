//! from: functionaljava/fj/test/GenTest.java
//! tests: J10002 nested-mapped-list
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8a8bee13e2d14638
import java.util.List;
import java.util.function.Consumer;
import java.util.function.Function;
import java.util.stream.Stream;

class NestedMappedList {
    interface Box<T> {
        <B> Box<B> map(Function<T, B> mapper);
    }
    <A> void use(Box<List<A>> box, Consumer<List<A>> action) {}

    void run(Box<Stream<String>> input) {
        use(input.map(s -> s.limit(3).toList()), list -> list.size());
    }
}
