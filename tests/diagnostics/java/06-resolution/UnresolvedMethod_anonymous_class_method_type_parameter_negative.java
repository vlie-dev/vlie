//! tests: J06005 bounded-type-parameter-of-an-anonymous-class-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a9258ddf8bab60f5
import java.util.AbstractSet;
import java.util.Iterator;
import java.util.Set;

abstract class View<E> extends AbstractSet<E> {
    abstract <S extends Set<E>> S copyInto(S set);

    static <E> View<E> of(Set<? extends E> source) {
        return new View<E>() {
            public Iterator<E> iterator() { return null; }

            public int size() { return source.size(); }

            @Override
            public <S extends Set<E>> S copyInto(S set) {
                set.addAll(source);
                return set;
            }
        };
    }
}
