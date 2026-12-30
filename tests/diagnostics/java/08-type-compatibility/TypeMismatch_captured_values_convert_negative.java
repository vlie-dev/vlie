//! tests: J08001 captured-values-convert
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b00f8501460b66b4
// A value whose type is a capture, or carries one, converts and operates as
// its bounds allow: unboxing, concatenation, iteration, `throw`, `switch`,
// comparison, member calls, `synchronized`, lambdas, inference and
// assignment back to the wildcard type. A capture's value assigns to its
// bound, and its members are its bound's.
import java.util.ArrayList;
import java.util.List;

class CapturedValues {
    static class Box<T> {
        T get() {
            return null;
        }

        List<T> all() {
            return null;
        }
    }

    enum Color { RED, GREEN }

    int unbox(Box<? extends Integer> b) {
        int x = b.get();
        return b.get() + x;
    }

    String concat(Box<?> b) {
        return "v" + b.get();
    }

    void each(Box<? extends Number> b) {
        for (Number n : b.all()) {
            n.intValue();
        }
        for (var n : b.all()) {
            n.intValue();
        }
    }

    void thrown(Box<? extends RuntimeException> b) {
        throw b.get();
    }

    int choose(Box<? extends Color> b) {
        Color color = b.get();
        switch (color) {
            case RED:
                return 1;
            default:
                return b.get().ordinal();
        }
    }

    boolean same(Box<?> a, Box<?> b) {
        return a.get() == b.get();
    }

    int call(Box<? extends CharSequence> b) {
        String s = b.get().toString();
        return b.get().length() + s.length();
    }

    void sync(Box<?> b) {
        synchronized (b.get()) {
        }
    }

    long lambdas(List<? extends Number> l) {
        l.forEach(n -> n.intValue());
        return l.stream().map(n -> n.doubleValue()).count();
    }

    <T> T generic(List<? extends T> l) {
        List<? extends T> copy = new ArrayList<>(l);
        T first = l.get(0);
        return copy.isEmpty() ? first : copy.get(0);
    }

    Object assign(List<?> a) {
        List<?> b = a;
        b = a;
        return (b = a).get(0);
    }

    Comparable<?> bound(Box<? extends Comparable<?>> b) {
        return b.get();
    }

    void addAll(List<Object> dst, List<?> src) {
        dst.addAll(src);
        dst.add(src.get(0));
    }
}
