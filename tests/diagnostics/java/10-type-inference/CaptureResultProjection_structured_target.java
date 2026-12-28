//! expect: none
//! verdict: javac 25.0.5 accept h=f130be4a5c9dac24
import java.util.*;
import java.util.function.*;

abstract class A {
    abstract <K> Map<K, ?> f();
    abstract <R, S> void g(Supplier<Map<R, S>> s);
    void ref() { g(this::f); }
    void lambda() { g(() -> f()); }
    void conditional(boolean flag) { g(flag ? this::f : null); }
    void switched(int value) { g(switch (value) { case 0 -> this::f; default -> null; }); }
}
