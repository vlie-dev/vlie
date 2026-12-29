//! tests: J11003 wildcard-argument-is-captured
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1ff8dcef99ae045d
import java.util.List;

class T {
    static <X> void take(List<X> l) { }
    static <X> X first(List<X> l) { return l.get(0); }

    void f(List<? extends Number> e, List<?> any, List<? super Integer> s) {
        take(e);
        take(any);
        take(s);
        Number n = first(e);
        Object o = first(s);
    }
}
