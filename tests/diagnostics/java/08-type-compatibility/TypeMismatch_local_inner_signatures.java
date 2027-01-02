//! tests: J08001 enclosing-arguments-in-body-class-signatures
//! varies: local constructors and methods, nested and inherited member types, lambda
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1d36ce9ca27c62f6
import java.util.Collections;
import java.util.List;
import java.util.function.Supplier;

class Parent<T> {
    class Cell {
        T item;

        T read() {
            return item;
        }
    }

    class Level<U> {
        class Deep {
            T outer;
            U inner;
        }

        Supplier<T> reader(Deep deep) {
            return new Supplier<T>() {
                Deep current = deep;

                public T get() {
                    U value = current.inner;
                    return current.outer;
                }
            };
        }
    }
}

class Child<T> extends Parent<T> {
    T read(Cell cell) {
        class Reader {
            Cell current;

            Reader(Cell part) {
                current = part;
            }

            <X> Cell identity(Cell part, X unused) {
                return part;
            }

            <X extends Cell> T extract(X part) {
                return part.read();
            }

            T get() {
                Supplier<T> action = () -> {
                    List<Cell> list = Collections.singletonList(current);
                    return list.get(0).read();
                };
                return action.get();
            }
        }
        Reader reader = new Reader(cell);
        T first = reader.identity(cell, 1).item;
        T second = reader.extract(cell);
        return reader.get();
    }
}

class Use {
    Parent<String> inherit() {
        return new Parent<String>() {
            Cell current;

            String read() {
                List<Cell> cells = Collections.singletonList(current);
                return cells.get(0).read();
            }
        };
    }
}
