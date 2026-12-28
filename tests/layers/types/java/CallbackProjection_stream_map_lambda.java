import java.util.*;
import java.util.stream.*;

abstract class A {
    abstract <T> Map<?, T> f(T t);
    void m(Stream<A> s) { s.map(a -> a.f("x")); }
}
