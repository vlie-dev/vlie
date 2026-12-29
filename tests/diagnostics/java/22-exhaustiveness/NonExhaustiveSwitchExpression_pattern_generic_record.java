//! tests: J22001 exhaustive-generic-record-patterns
//! verdict: javac 27.0.1.1 reject h=ab8e9cb19bdaa577 compiler.err.not.exhaustive.details@9:16
sealed interface Shape permits Circle, Square {}
record Circle() implements Shape {}
record Square() implements Shape {}
record Box<T>(T value) {}
class T {
    int incomplete(Box<Shape> box) {
        return switch (box) {
//             ^^^^^^ J22001 generic-record-pattern-missing-component-subtype
            case Box(Circle c) -> 1;
        };
    }

    int exhaustive(Box<Shape> box) {
        return switch (box) {
            case Box(Circle c) -> 1;
            case Box(Square s) -> 2;
        };
    }
}
