//! expect: none
//! verdict: javac 27.0.1.1 accept h=8851efae40aefcd0
import java.util.*;
import java.util.function.*;

abstract class A {
    abstract <K> Map<K, ?> f();
    abstract <R> void g(Supplier<R> s);
    void m() { g(this::f); }
}
