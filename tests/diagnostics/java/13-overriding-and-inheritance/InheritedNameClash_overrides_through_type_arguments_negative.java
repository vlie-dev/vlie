//! tests: J13023 overrides-through-type-arguments
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8d30bfaf21c2e8c3
import java.util.AbstractList;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.function.Function;

class Shapes {
    interface Sink<X> {
        void put(X value);
    }

    static class Box<T> {
        void put(T value) {}

        <U> U map(Function<T, U> f) {
            return null;
        }
    }

    static class Strings extends Box<String> implements Sink<String> {
        public void put(String value) {}

        <U> U map(Function<String, U> f) {
            return null;
        }
    }

    static class Raw extends Box {
        void put(Object value) {}
    }

    abstract static class Order implements Comparator<String> {
        public int compare(String a, String b) {
            return 0;
        }
    }

    static class Names extends ArrayList<String> {
        public boolean add(String s) {
            return true;
        }
    }

    abstract static class View<E> extends AbstractList<E> {
        public E get(int index) {
            return null;
        }

        public boolean add(E e) {
            return false;
        }
    }

    static class Overloads extends Box<String> {
        void put(Integer value) {}

        void put(List<String> values) {}
    }
}
