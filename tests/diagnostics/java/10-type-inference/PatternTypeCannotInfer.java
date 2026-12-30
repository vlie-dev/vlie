//! tests: J10008 argument-outside-bound
//! verdict: javac 27.0.1.1 reject h=36a4bd613652fc47 compiler.err.pattern.type.cannot.infer@9:30
class Patterns {
    interface Shape<T> { }

    record Measure<T extends Number>() implements Shape<T> { }

    void run(Shape<String> shape) {
        if (shape instanceof Measure()) { }
//~^ J10008 argument-outside-bound
    }
}
