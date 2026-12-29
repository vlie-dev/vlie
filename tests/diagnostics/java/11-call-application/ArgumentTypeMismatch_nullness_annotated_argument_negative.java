//! tests: J11003 nullness-annotated-argument
//! expect: none
//! verdict: javac 27.0.1.1 accept h=25e2f3439c1021ff
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.TYPE_USE)
@interface Nullable {}

abstract class Deque<E> {
    @Nullable E first;
    E plain;

    void use() {
        new Linked(first);
        new Linked(plain);
        take(first);
        new Linked(first) {};
        new Static<E>(first) {};
    }

    void take(@Nullable E e) {}

    class Linked {
        Linked(@Nullable E start) {}
    }

    static class Static<T> {
        Static(T start) {}
    }
}
