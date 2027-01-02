//! tests: J08001 enclosing-arguments-in-body-class-signatures
//! varies: allocations, class bounds, diamond and constructor references
//! expect: none
//! verdict: javac 27.0.1.1 accept h=23f5a2d606c2d36f
import java.util.function.Function;

class Parent<T> {
    class Cell {
        T read() { return null; }
    }

    class Holder<X> {
        Holder(X item) {}
    }
}

class Use {
    Parent<String> make() {
        return new Parent<String>() {
            Cell current;

            String read() {
                Holder<Cell> holder = new Holder<Cell>(current);
                class Bounded<X extends Cell> {
                    String value(X cell) { return cell.read(); }
                }
                class Box<X> {
                    Box(Function<Cell, X> fn) {}
                }
                Box<String> box = new Box<>(c -> c.read());
                Function<Function<Cell, String>, Box<String>> factory = Box::new;
                Box<String> made = factory.apply(c -> c.read());
                return new Bounded<Cell>().value(current);
            }
        };
    }
}

class Container<T> {
    class Entry {
        T item;
    }

    T extract(Entry entry) { return entry.item; }

    Function<Entry, T> extractor() {
        return this::extract;
    }
}
