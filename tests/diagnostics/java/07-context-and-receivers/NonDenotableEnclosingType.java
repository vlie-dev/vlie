//! verdict: javac 27.0.1.1 reject h=5f29d3888312726c compiler.err.enclosing.class.type.non.denotable@6:9
class Box<T> {
    class Cell { }

    void open(Box<?> other) {
        other.new Cell() { };
//~^ J07018 wildcard-typed-parameter-qualifies-anonymous-class
    }
}
