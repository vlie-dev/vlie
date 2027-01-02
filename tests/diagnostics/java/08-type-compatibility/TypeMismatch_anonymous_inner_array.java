//! tests: J08001 enclosing-arguments-in-body-class-signatures
//! varies: array component type and a direct field of an inner class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e115f8b2a6b8c6ed
import java.util.function.Supplier;

class Slots<T> {
    class Cell {
        T item;
    }

    Cell[] cells;

    Supplier<T> reader() {
        return new Supplier<T>() {
            final Cell[] array = cells;
            final Cell first = array[0];

            public T get() {
                return first.item;
            }
        };
    }
}
