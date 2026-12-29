//! expect: none
//! verdict: javac 27.0.1.1 accept h=c1822f841fe36570
import java.util.*;
import java.util.function.*;

abstract class A {
    abstract <K> Map<K, ?> f();
    static <R> void g(Supplier<R> s) {}
    static <T> T id(T t) { return t; }
    void nonNull() { g(() -> Objects.requireNonNull(f())); }
    void identity() { g(() -> id(f())); }
    void conditional(boolean flag) { g(() -> flag ? f() : null); }
    void switched(int value) { g(() -> switch (value) { case 0 -> f(); default -> null; }); }
}
