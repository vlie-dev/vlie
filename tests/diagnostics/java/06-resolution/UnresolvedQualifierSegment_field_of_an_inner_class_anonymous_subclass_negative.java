//! tests: J06001 field-inherited-from-an-inner-class-by-an-anonymous-subclass
//! expect: none
//! verdict: javac 27.0.1.1 accept h=90ff4e2079488327
import java.util.Iterator;

class Deque<E> {
    E first;

    Iterator<E> iterator() {
        return new Cursor(first) {
            @Override
            E computeNext() {
                return cursor.toString() == null ? null : cursor;
            }
        };
    }

    abstract class Cursor implements Iterator<E> {
        E cursor;

        Cursor(E start) { cursor = start; }

        abstract E computeNext();

        public boolean hasNext() { return cursor != null; }

        public E next() { return computeNext(); }
    }
}
