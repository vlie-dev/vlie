//! expect: none
//! verdict: javac 27.0.1.1 accept h=05000cda78e0dd14
import java.util.*;
import java.util.stream.*;

class A {
    static class M<T, X> extends ArrayList<X> {}
    static <T> M<? extends Number, T> c() { return null; }
    Object m(List<? extends Number> l) {
        return l.stream().collect(Collectors.toCollection(A::c));
    }
}
