//! tests: J09010 record-pattern-that-infers-nothing
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 reject h=b08521d68a34473a compiler.err.pattern.type.cannot.infer@10:30 compiler.warn.raw.class.use@10:30
class Patterns {
    interface Shape<T> { }

    record Measure<T extends Number>() implements Shape<T> { }

    void run(Shape<String> shape) {
        if (shape instanceof Measure()) { }
//~^ J09010 record-pattern-that-infers-nothing
//~^^ J10008 argument-outside-bound
    }
}
