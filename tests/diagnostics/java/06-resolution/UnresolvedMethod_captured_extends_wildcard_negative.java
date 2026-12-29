//! tests: J06005 method-found-on-captured-extends-wildcard
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c83c07eb906707b3
import java.util.List;

class T {
    static <X> X first(List<X> l) { return l.get(0); }
    static <X> void swap(List<X> l, int i, int j) { l.set(i, l.get(j)); }

    int f(List<? extends Number> l, List<?> any) {
        swap(any, 0, 1);
        return first(l).intValue();
    }
}
