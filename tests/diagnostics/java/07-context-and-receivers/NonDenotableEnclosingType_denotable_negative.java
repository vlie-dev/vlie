//! tests: J07018 denotable-qualifier-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3cba613937011766
import java.util.List;

class Box<T> {
    class Cell { }

    void open(Box<String> other, Box<List<?>> nested, Box<?> any) {
        other.new Cell() { };
        nested.new Cell() { };
        any.new Cell();
    }
}
