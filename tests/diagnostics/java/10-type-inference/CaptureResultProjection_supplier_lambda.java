//! expect: none
//! verdict: javac 27.0.1.1 accept h=d7925dc0098b516c
import java.util.*;
import java.util.function.*;

abstract class A {
    abstract <K> Map<K, ?> f();
    abstract <R> void g(Supplier<R> s);
    void m() { g(() -> f()); }
}
