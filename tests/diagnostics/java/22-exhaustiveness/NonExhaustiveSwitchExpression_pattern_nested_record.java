//! tests: J22001 exhaustive-nested-record-patterns
//! verdict: javac 27.0.1.1 reject h=d34da16842e7b4c0 compiler.err.not.exhaustive.details@8:16 compiler.err.not.exhaustive.statement.details@16:9
sealed interface S permits A, B {}
record A(int x) implements S {}
record B(S s) implements S {}
class T {
    int missingOuterSubtype(S s) {
        return switch (s) {
//             ^^^^^^ J22001 nested-record-patterns-missing-subtype
            case B(A a) -> 1;
            case B(B b) -> 2;
        };
    }

    void missingNestedSubtype(S s) {
        switch (s) {
//      ^^^^^^ J22002 nested-record-patterns-missing-component-subtype
            case A a -> {}
            case B(A a) -> {}
        }
    }

    int exhaustive(S s) {
        return switch (s) {
            case A a -> 0;
            case B(A a) -> 1;
            case B(B b) -> 2;
        };
    }
}
