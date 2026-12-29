//! tests: J50002 local-read-by-statement
//! expect: none
//! enable: J50002, J50003
//! verdict: javac 27.0.1.1 accept h=49b18603046b81dc
// Each local's value is read by the statement or expression that uses it: a
// resource reference, a switch guard, a nested lambda, a local record's
// arguments, an array initializer, `assert`, `synchronized`, every loop form,
// a switch selector and block, `yield`, a conditional, a labeled `break`, an
// anonymous class's arguments, a `catch` and a `finally`, `instanceof`,
// `throw` and an increment's own value.
import java.io.StringReader;
import java.util.List;
import java.util.function.Supplier;

class UnusedLocalVariable_read_by_statements_negative {
    interface Shape {}
    record Circle(int r) implements Shape {}

    int g(int a) {
        return a;
    }

    void resourceReference() throws Exception {
        StringReader reader = new StringReader("x");
        try (reader) {
            g(1);
        }
    }

    int switchGuard(Object o, int limit) {
        int bound = limit + 1;
        return switch (o) {
            case Integer i when i > bound -> 1;
            default -> 0;
        };
    }

    Supplier<Supplier<Integer>> nestedLambda() {
        int deep = 4;
        return () -> () -> deep;
    }

    int localRecord() {
        int seed = 2;
        record Pair(int a, int b) {}
        Pair p = new Pair(seed, seed);
        return p.a();
    }

    int[] arrayInit() {
        int first = 1;
        int[] values = {first, 2};
        values[0] = 5;
        return values;
    }

    void assertion(int n) {
        boolean ok = n > 0;
        assert ok : "bad";
    }

    void locked() {
        Object lock = new Object();
        synchronized (lock) {
            g(1);
        }
    }

    int forEachOverLocal() {
        List<Integer> items = List.of(1, 2);
        int total = 0;
        for (int item : items) {
            total += item;
        }
        return total;
    }

    int forLoop(int n) {
        int acc = 0;
        for (int i = 0, j = n; i < j; i++, j--) {
            acc += i;
        }
        return acc;
    }

    int doWhile() {
        int x;
        do {
            x = g(0);
        } while (x != 0);
        return x;
    }

    int switchSelector(int n) {
        int key = n % 3;
        switch (key) {
            case 0:
                int local = 1;
                return local;
            case 1:
                local = 2;
                return local;
            default:
                return 0;
        }
    }

    int yielded(int n) {
        int base = n * 2;
        return switch (n) {
            case 1 -> {
                int extra = base + 1;
                yield extra;
            }
            default -> base;
        };
    }

    int conditional(boolean c) {
        int a = 1;
        int b = 2;
        return c ? a : b;
    }

    int blankFinal(boolean c) {
        final int x;
        if (c) {
            x = 1;
        } else {
            x = 2;
        }
        return x;
    }

    int labeled(int n) {
        int found = -1;
        outer:
        for (int i = 0; i < n; i++) {
            for (int j = 0; j < n; j++) {
                if (i * j == n) {
                    found = i;
                    break outer;
                }
            }
        }
        return found;
    }

    Object anonymousArgument() {
        int size = 3;
        return new java.util.ArrayList<Integer>(size) {};
    }

    int catchReadsEarlierWrite() {
        int state = 0;
        try {
            state = 1;
            g(state);
            state = 2;
            g(2);
        } catch (RuntimeException e) {
            return state;
        } finally {
            g(3);
        }
        return 0;
    }

    int whileTrue(boolean c) {
        int x = 0;
        while (true) {
            x = x + 1;
            if (c) {
                break;
            }
        }
        return x;
    }

    String instanceOf(Object o) {
        Object value = o;
        if (value instanceof String s) {
            return s;
        }
        return "";
    }

    int shortCircuit(boolean a) {
        int x = 0;
        boolean ok = a && (x = g(1)) > 0;
        return ok ? x : 0;
    }

    int thrown(boolean c) {
        RuntimeException error = new RuntimeException();
        if (c) {
            throw error;
        }
        return 0;
    }

    int innerCreation() {
        UnusedLocalVariable_read_by_statements_negative outer =
                new UnusedLocalVariable_read_by_statements_negative();
        Circle circle = new Circle(1);
        return outer.g(circle.r());
    }

    int postIncrementValue() {
        int i = 0;
        int j = i++;
        return i + j;
    }

    int tryFinallyOverwrite() {
        int r = 0;
        try {
            r = g(1);
        } finally {
            g(r);
        }
        return r;
    }
}
