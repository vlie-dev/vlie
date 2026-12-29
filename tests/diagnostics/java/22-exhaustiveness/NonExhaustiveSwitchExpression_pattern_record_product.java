//! tests: J22001 exhaustive-record-product
//! tests: J22001 exhaustive-unnamed-record-components
//! tests: J22001 guarded-record-pattern-with-total-case
//! tests: J22001 exhaustive-record-and-enum-constant-patterns
//! verdict: javac 27.0.1.1 reject h=eeb21ad306f488e4 compiler.err.not.exhaustive.details@15:16 compiler.err.not.exhaustive.details@37:16 compiler.err.not.exhaustive.details@44:16 compiler.err.not.exhaustive.details@58:16
sealed interface S permits A, B {}
record A() implements S {}
record B() implements S {}
record Pair(S left, S right) {}
sealed interface Result permits Status, Data {}
enum Status implements Result { OK, ERROR }
record Data(int n) implements Result {}
class T {
    int diagonal(Pair pair) {
        return switch (pair) {
//             ^^^^^^ J22001 record-product-missing-combinations
            case Pair(A _, A _) -> 1;
            case Pair(B _, B _) -> 2;
        };
    }

    int exhaustive(Pair pair) {
        return switch (pair) {
            case Pair(A _, S _) -> 1;
            case Pair(B _, A _) -> 2;
            case Pair(S _, B _) -> 3;
        };
    }

    int unnamed(Pair pair) {
        return switch (pair) {
            case Pair(_, _) -> 1;
        };
    }

    int openSelector(Object value) {
        return switch (value) {
//             ^^^^^^ J22001 open-selector-multi-label-patterns
            case A _, B _ -> 1;
        };
    }

    int guarded(Pair pair, boolean condition) {
        return switch (pair) {
//             ^^^^^^ J22001 guarded-record-pattern-missing-coverage
            case Pair(_, _) when condition -> 1;
        };
    }

    int guardedExhaustive(Pair pair, boolean condition) {
        return switch (pair) {
            case Pair(_, _) when condition -> 1;
            case Pair(_, _) -> 2;
        };
    }

    int missingEnumConstant(Result value) {
        return switch (value) {
//             ^^^^^^ J22001 record-and-enum-constant-missing-coverage
            case Status.OK -> 1;
            case Data(int n) -> n;
        };
    }

    int exhaustiveEnumConstants(Result value) {
        return switch (value) {
            case Status.OK, Status.ERROR -> 1;
            case Data(int n) -> n;
        };
    }
}
