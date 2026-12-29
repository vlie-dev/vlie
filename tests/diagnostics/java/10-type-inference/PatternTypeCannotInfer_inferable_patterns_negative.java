//! tests: J10008 inferable-patterns
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c462ef46aa6e894c
class Patterns {
    interface Shape<T> { }

    record Measure<T extends Number>() implements Shape<T> { }

    record Box<T>(T content) implements Shape<T> { }

    void run(Shape<Integer> numbers, Shape<?> any, Object o, Shape<String> strings) {
        if (numbers instanceof Measure()) { }
        if (any instanceof Measure()) { }
        if (o instanceof Measure()) { }
        if (strings instanceof Box(var content)) { }
    }
}
