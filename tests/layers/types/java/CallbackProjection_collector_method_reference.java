import java.util.*;
import java.util.stream.*;

class A {
    static class M<T, X> extends ArrayList<X> {}
    static <T> M<? extends Number, T> c() { return null; }
    Object m(List<? extends Number> l) {
        return l.stream().collect(Collectors.toCollection(A::c));
    }
}
