//! tests: J11003 joined-collector-with-method-reference
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bf65d00f73969d4a
// A collector call joined with `collect`, whose own nested `identity()` joins
// it in turn, takes its value type from the method reference's result once
// the reference's echoed parameters are dropped, so the map is a
// `Map<Int, Int>` (caffeine's `CacheTest`); and one whose stream's element
// Vlie can't type stays apart from the joint solve, so `timers` is no
// `List<Object>` (caffeine's `TimerWheelTest`).
import java.util.List;
import java.util.Map;
import java.util.function.Function;
import java.util.stream.Collector;
import java.util.stream.Collectors;
import java.util.stream.LongStream;

class JoinedCollector {
    static final class Int {
        Int negate() {
            return this;
        }
    }

    static final class Timer {
        Timer(long time) {}
    }

    static <T, K, V> Collector<T, ?, Map<K, V>> toImmutableMap(
            Function<? super T, ? extends K> keys, Function<? super T, ? extends V> values) {
        return null;
    }

    static <E> Collector<E, ?, List<E>> toImmutableList() {
        return Collectors.toList();
    }

    void schedule(Timer timer) {}

    void run(List<Int> ints, Map<Int, Int> map) {
        var entries = ints.stream().collect(toImmutableMap(Function.identity(), Int::negate));
        map.putAll(entries);
        var timers = LongStream.range(0, 10).mapToObj(Timer::new).collect(toImmutableList());
        for (var timer : timers) {
            schedule(timer);
        }
    }
}
