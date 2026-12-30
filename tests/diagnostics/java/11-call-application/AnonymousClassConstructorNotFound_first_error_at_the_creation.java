//! tests: J11015 first-error-at-the-creation
//! verdict: javac 27.0.1.1 reject h=9a7b144fe1d50a05 compiler.err.cant.apply.symbols(-,kindname.constructor)@41:9 compiler.err.cant.apply.symbol(compiler.misc.varargs.argument.mismatch,kindname.constructor)@43:9 compiler.err.cant.apply.symbol(compiler.misc.varargs.argument.mismatch,kindname.constructor)@45:9 compiler.err.cant.apply.symbols(-,kindname.constructor)@47:9 compiler.err.report.access@49:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@51:19 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@53:18 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@55:13
class Gauge {
    Gauge(int value) {
    }

    Gauge(long value) {
    }
}

class Meter {
    Meter(int... values) {
    }
}

class Range {
    Range(int low) {
    }

    Range(int low, int high) {
    }
}

class Lock {
    private Lock(int id) {
    }
}

class Box<T> {
    Box(Integer size) {
    }
}

class Dial {
    Dial(int value) {
    }
}

class Panel {
    void show() {
        new Gauge("high") {};
//~^ J11002
        new Meter("one") {};
//~^ J11004
        new Meter(1, "two") {};
//~^ J11004
        new Range() {};
//~^ J11002
        new Lock(1) {};
//~^ J04001
        new Box<>("big") {};
//~^ J11003
        new Dial("low");
//~^ J11003
        set("on");
//~^ J11003
    }

    void set(int value) {
    }
}
