//! tests: J10003 generic-constructor-within-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=04c3c99e461224c8
import java.util.List;

class Gauge {
    <T extends Number> Gauge(T value) {
    }

    <T extends Comparable<T>> Gauge(T first, T second) {
    }

    <T extends Number> Gauge(List<T> values, int scale) {
    }
}

enum Level {
    LOW(1),
    HIGH(2.5);

    <T extends Number> Level(T rank) {
    }
}

class Panel {
    void show(List<Integer> values) {
        new Gauge(1);
        new Gauge(2L) {
        };
        new Gauge((Integer) null);
        new Gauge("a", "b");
        new Gauge(values, 3);
    }
}
