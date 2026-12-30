//! tests: J11002 classpath-overloads-reject-argument
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5478f04aecc8b718
import java.util.function.Supplier;
import java.util.function.ToDoubleFunction;

interface Meter {
    static Meter builder(String name, String type, Iterable<String> measurements) { return null; }
}

interface Gauge extends Meter {
    static <T> Gauge builder(String name, T obj, ToDoubleFunction<T> f) { return null; }
    static Gauge builder(String name, Supplier<Number> f) { return null; }
}

class Stats {
    int getTotal() { return 0; }
}

class Use {
    Gauge g(Stats stats) {
        return Gauge.builder("total", stats, Stats::getTotal);
    }
}
