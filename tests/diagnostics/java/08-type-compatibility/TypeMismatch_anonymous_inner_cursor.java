//! tests: J08001 enclosing-arguments-in-body-class-signatures
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9ca396bf9fe82ba2
import java.util.Iterator;
import java.util.List;

class Store<T extends Number> {
    class Cell {
        T item;
    }

    List<Cell> cells;

    Iterator<T> values() {
        return new Iterator<T>() {
            final Iterator<Cell> cursor = cells.iterator();

            public boolean hasNext() {
                return cursor.hasNext();
            }

            public T next() {
                return cursor.next().item;
            }
        };
    }
}
