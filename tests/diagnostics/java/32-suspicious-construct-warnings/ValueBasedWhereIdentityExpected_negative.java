//! tests: J32006 identity-not-required-or-not-value-based
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0457543b0180c762
import java.lang.ref.WeakReference;
import java.util.List;
import java.util.Optional;
import java.util.WeakHashMap;

class NearMisses<X extends Integer> {
    WeakReference<String> identityClass;
    WeakReference<? extends Integer> wildcard;
    WeakReference<X> typeVariable;
    WeakHashMap<String, Integer> valueOnly;
    Optional<Integer> noIdentityParameter;
    List<Integer> plainList;

    <U extends Object & Comparable<String>> void intersection() {
    }

    void arguments(int primitive, Integer boxed, X x, Number n, Object o) {
        new WeakReference<Object>(primitive);
        new WeakReference<Object>(x);
        new WeakReference<Object>(n);
        new WeakReference<Object>(boxed + 1);
        new WeakReference<Object>(o) {};
        new WeakReference<>("text");
        new WeakHashMap<Object, Integer>().put(o, boxed);
        Object cast = (Comparable<String> & Runnable) null;
    }
}
