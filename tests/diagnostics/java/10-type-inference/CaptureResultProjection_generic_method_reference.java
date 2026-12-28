//! expect: none
//! verdict: javac 25.0.5 accept h=8851efae40aefcd0
import java.util.*;
import java.util.function.*;

abstract class A {
    abstract <K> Map<K, ?> f();
    abstract <R> void g(Supplier<R> s);
    void m() { g(this::f); }
}
