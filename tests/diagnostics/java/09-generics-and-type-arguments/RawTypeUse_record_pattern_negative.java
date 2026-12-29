//! tests: J09010 record-pattern
//! expect: none
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 accept h=77f9dfb46b41f546
class Patterns {
    interface Shape<T> { }

    record Box<T>(T content) implements Shape<T> { }

    void run(Shape<String> shape, Object o) {
        if (shape instanceof Box(var content)) { }
        if (o instanceof Box(var content)) { }
        switch (shape) {
            case Box(var content) -> { }
            default -> { }
        }
    }
}
