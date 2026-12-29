//! tests: J09014 safe-varargs-array-keeps-its-type
//! expect: none
//! xlint: varargs
//! verdict: javac 27.0.1.1 accept h=2a9add420001584f
import java.util.List;
import java.util.Objects;
import java.util.Optional;

class Holder<E> {
    static void plain(Object... os) {}
    static <X> X same(X x) { return x; }
    static <X> void both(X a, X b) {}
    static <X> List<X> one(X x) { return null; }

    Holder(Object... os) {}

    @SafeVarargs
    static <T> void keep(T... elems) {
        plain(elems);
        same(elems);
        both(elems, elems);
        one(elems);
        Optional.of(elems);
        Objects.requireNonNull(elems);
        new Holder<String>(elems);
        var copy = elems;
        copy = elems;
        boolean empty = elems == null;
        String text = "" + elems;
        synchronized (elems) {
        }
        for (T t : elems) {
        }
        new Object() {
            void inner() {
                plain(elems);
                Object o = elems;
            }
        };
    }
}
