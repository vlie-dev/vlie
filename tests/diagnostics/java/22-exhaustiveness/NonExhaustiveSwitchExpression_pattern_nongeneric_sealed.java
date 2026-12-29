//! tests: J22001 exhaustive-generic-record-over-nongeneric-supertype
//! tests: J22002 exhaustive-bounded-record-over-nongeneric-supertype
//! tests: J22001 exhaustive-mixed-enum-labels
//! verdict: javac 27.0.1.1 reject h=c4472a0c9edcc582 compiler.err.not.exhaustive.details@16:16 compiler.err.not.exhaustive.statement.details@31:9 compiler.err.not.exhaustive.details@45:16
sealed interface G permits Wrapper, Plain {}
record Wrapper<T>(T value) implements G {}
record Plain() implements G {}
sealed interface Shape permits Circle, Square {}
record Circle() implements Shape {}
record Square() implements Shape {}
sealed interface Bound permits ShapeBox {}
record ShapeBox<T extends Shape>(T value) implements Bound {}
enum E { A, B, C }
class T {
    int incomplete(G value) {
        return switch (value) {
//             ^^^^^^ J22001 generic-record-over-nongeneric-supertype-missing-coverage
            case Plain() -> 0;
            case Wrapper(String s) -> 1;
        };
    }

    int exhaustive(G value) {
        return switch (value) {
            case Plain() -> 0;
            case Wrapper(var x) -> 1;
        };
    }

    void incompleteStatement(Bound value) {
        switch (value) {
//      ^^^^^^ J22002 bounded-record-over-nongeneric-supertype-missing-component-subtype
            case ShapeBox(Circle c) -> {}
        }
    }

    void exhaustiveStatement(Bound value) {
        switch (value) {
            case ShapeBox(Circle c) -> {}
            case ShapeBox(Square s) -> {}
        }
    }

    int incompleteEnum(E e) {
        return switch (e) {
//             ^^^^^^ J22001 mixed-enum-labels-missing-constant
            case A, E.B -> 1;
        };
    }

    int exhaustiveEnum(E e) {
        return switch (e) {
            case A, E.B, C -> 1;
        };
    }
}
