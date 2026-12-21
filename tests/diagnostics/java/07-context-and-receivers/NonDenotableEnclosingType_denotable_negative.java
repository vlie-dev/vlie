//! tests: J07018 denotable-qualifier-type
//! expect: none
//! verdict: javac 25.0.5 accept h=3cba613937011766
import java.util.List;

class Box<T> {
    class Cell { }

    void open(Box<String> other, Box<List<?>> nested, Box<?> any) {
        other.new Cell() { };
        nested.new Cell() { };
        any.new Cell();
    }
}
