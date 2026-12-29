//! tests: J08001 local-class-own-method-call-types
//! expect: none
//! verdict: javac 27.0.1.1 accept h=05ce25dae3176dab
// A local class's own methods, called by their simple names, return types
// named by the class's own type parameters, the declaring method's and the
// enclosing class's, and a generic one infers its own: each initializes a
// variable of that type.
import java.util.Iterator;
import java.util.List;

class Typed<C> {
    <T> void m(T seed, C outer) {
        class Box<E> {
            E e;

            E get() { return e; }

            T seed() { return seed; }

            C outer() { return outer; }

            <U> U id(U u) { return u; }

            List<E> all() { return null; }

            Box<E> self() { return this; }

            void use() {
                E x = get();
                T t = seed();
                C c = outer();
                String s = id("a");
                List<E> l = all();
                E y = self().get();
                for (E w : all()) { }
                Iterator<E> it = all().iterator();
            }
        }
        Object o = new Object() {
            T seed() { return seed; }

            <U> U id(U u) { return u; }

            void use() {
                T t = seed();
                String s = id("a");
                Runnable r = () -> { T t2 = seed(); };
            }
        };
    }
}
