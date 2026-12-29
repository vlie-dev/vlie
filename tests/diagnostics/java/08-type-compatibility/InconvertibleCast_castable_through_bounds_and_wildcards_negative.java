//! tests: J08007 castable-through-bounds-and-wildcards
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0a5d18e183cc9896
import java.io.Serializable;
import java.util.ArrayList;
import java.util.Collection;
import java.util.List;
import java.util.Map;

class Casts<E extends Number> {
    class Outer<S> {
        class Inner<T> {}
    }

    @SuppressWarnings("unchecked")
    <T, C extends Collection<T>> void run(
            Object any,
            List<T> ts,
            Collection<? extends Number> numbers,
            Outer<? super Number>.Inner<Long> inner,
            Map<String, List<T>> map,
            C collection,
            E element,
            T t,
            String text) {
        Object a = (ArrayList<T>) ts;
        Object b = (List<String>) any;
        Object c = (List<Integer>) numbers;
        Object d = (Outer<Number>.Inner<Long>) inner;
        Object e = (Comparable<String>) text;
        Object f = (Runnable) any;
        Object g = (T) any;
        Object h = (String) t;
        Object i = (Map<String, List<T>>) map;
        Object j = (Serializable) ts;
        Object k = (List<T>) collection;
        Object l = (Integer) element;
        Object m = (CharSequence) text;
        Object n = (List<? super Integer>) numbers;
    }
}
