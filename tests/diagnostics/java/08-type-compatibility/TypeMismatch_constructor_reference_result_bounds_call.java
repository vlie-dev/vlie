//! tests: J08001 constructor-reference-result-bounds-call
//! verdict: javac 27.0.1.1 reject h=ef45f1d748893e87 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@27:29 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@30:28 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@33:30
// A constructor reference's result is the class it creates (JLS 15.13.1),
// so it bounds the enclosing call's variable in the function type's result:
// `mapToObj(Timer::new)` is a `Stream<Timer>`, and a generic class's type
// arguments come from the function type's parameters, as a diamond's do.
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

class ConstructorReference {
    static <R> R apply(Function<String, R> f) { return null; }

    void m() {
        var timers = IntStream.range(0, 3).mapToObj(Timer::new).collect(Collectors.toList());
        String timersText = timers;
//                          ^ J08001 constructor-reference-result-bounds-call
        var boxes = Stream.of("a").map(Box::new);
        String boxesText = boxes;
//                         ^ J08001 constructor-reference-result-bounds-call
        var builder = apply(StringBuilder::new);
        String builderText = builder;
//                           ^ J08001 constructor-reference-result-bounds-call
    }
}
