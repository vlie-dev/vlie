//! tests: J10003 generic-constructor
//! verdict: javac 27.0.1.1 reject h=21dde2ed448bea94 compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.constructor)@14:8 compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.constructor)@23:9 compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.constructor)@25:9 compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.constructor)@28:9
class Gauge {
    <T extends Number> Gauge(T value) {
    }
}

class Pair {
    <T extends Comparable<String>> Pair(T first, T second) {
    }
}

enum Level {
    LOW("low");
//     ^ J10003 generic-constructor

    <T extends Number> Level(T rank) {
    }
}

class Panel {
    void show() {
        new Gauge("high");
//      ^ J10003 generic-constructor
        new Gauge('c') {
//      ^ J10003 generic-constructor
        };
        new Pair(1, 2);
//      ^ J10003 generic-constructor
    }
}
