//! expect: none
//! verdict: javac 25.0.5 accept h=d7925dc0098b516c
import java.util.*;
import java.util.function.*;

abstract class A {
    abstract <K> Map<K, ?> f();
    abstract <R> void g(Supplier<R> s);
    void m() { g(() -> f()); }
}
