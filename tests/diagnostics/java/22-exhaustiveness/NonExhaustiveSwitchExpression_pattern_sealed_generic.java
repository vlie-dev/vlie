//! tests: J22001 exhaustive-applicable-sealed-record-patterns
//! tests: J22001 exhaustive-sealed-generic-record-components
//! tests: J22001 exhaustiveness-excludes-incompatible-repeated-type-arguments
//! verdict: javac 27.0.1.1 reject h=751cb845687ef722 compiler.err.not.exhaustive.details@20:16 compiler.err.not.exhaustive.details@34:16
sealed interface S<T> permits A, B, C {}
record A(int n) implements S<Integer> {}
record B(int n) implements S<Integer> {}
record C(String text) implements S<String> {}
sealed interface Shape permits Circle, Square {}
record Circle() implements Shape {}
record Square() implements Shape {}
sealed interface G<T> permits Wrapper, Empty {}
record Wrapper<T>(T value) implements G<T> {}
record Empty<T>() implements G<T> {}
sealed interface Duo<X, Y> permits Same, Different {}
record Same<X>(X value) implements Duo<X, X> {}
record Different(int n) implements Duo<Integer, String> {}
class T {
    int incomplete(S<Integer> value) {
        return switch (value) {
//             ^^^^^^ J22001 applicable-sealed-record-pattern-missing-subtype
            case A(int n) -> n;
        };
    }

    int exhaustive(S<Integer> value) {
        return switch (value) {
            case A(int n) -> n;
            case B(int n) -> n;
        };
    }

    int incompleteGeneric(G<Shape> value) {
        return switch (value) {
//             ^^^^^^ J22001 sealed-generic-record-pattern-missing-component-subtype
            case Empty() -> 0;
            case Wrapper(Circle c) -> 1;
        };
    }

    int exhaustiveGeneric(G<Shape> value) {
        return switch (value) {
            case Empty() -> 0;
            case Wrapper(Circle c) -> 1;
            case Wrapper(Square s) -> 2;
        };
    }

    int repeatedArguments(Duo<Integer, String> value) {
        return switch (value) {
            case Different(int n) -> n;
        };
    }
}
