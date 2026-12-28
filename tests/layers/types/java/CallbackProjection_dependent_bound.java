import java.util.*;
import java.util.function.*;

abstract class A {
    abstract <T> Map<T, ?> f();
    abstract <V, R extends Map<String, V>> V g(Supplier<R> s);
    Object ref() { return g(this::f); }
    Object lambda() { return g(() -> f()); }
}
