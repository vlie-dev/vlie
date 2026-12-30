//! tests: J11006 anonymous-generic-method-cast
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3dcf94db03298a87
import java.util.ArrayList;
import java.util.Iterator;
import java.util.List;

class Lists {
    @SafeVarargs
    static <E> ArrayList<E> make(E... elements) {
        return new ArrayList<>();
    }

    static <E> ArrayList<E> make(Iterable<? extends E> elements) {
        return new ArrayList<>();
    }

    static <E> ArrayList<E> make(Iterator<? extends E> elements) {
        return new ArrayList<>();
    }

    abstract static class Mutation {
        abstract <T> List<T> mutate(List<T> list);
    }

    static final Mutation NULLS_FIRST = new Mutation() {
        @Override
        <T> List<T> mutate(List<T> list) {
            List<T> result = make((T) null);
            result.addAll(list);
            return result;
        }
    };

    enum Order {
        FIRST {
            @Override
            <T> List<T> mutate(List<T> list) {
                List<T> result = make((T) null);
                return result;
            }
        };

        abstract <T> List<T> mutate(List<T> list);
    }
}
