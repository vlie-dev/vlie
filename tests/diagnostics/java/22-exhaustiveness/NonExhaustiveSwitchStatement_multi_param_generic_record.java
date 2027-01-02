//! tests: J22002 multi-param-generic-record-missing
//! verdict: javac 27.0.1.1 reject h=e4f93e3e4d664b6c compiler.err.not.exhaustive.statement.details@17:9 compiler.err.not.exhaustive.statement.details@26:9 compiler.err.not.exhaustive.statement.details@35:9

import java.util.List;

class NonExhaustiveSwitchStatementMultiParamGenericRecord {
    sealed interface S1 permits A, B {}
    final class A implements S1 {}
    final class B implements S1 {}
    sealed interface S2 permits C, D {}
    final class C implements S2 {}
    final class D implements S2 {}
    sealed interface Both<X, Y> permits Pair {}
    record Pair<X, Y>(X x, Y y) implements Both<X, Y> {}

    void sealedGenericSelector(Both<S1, S2> b) {
        switch (b) {
        //~^ J22002 multi-param-generic-record-missing
            case Pair(A a, C c) -> {}
            case Pair(A a, D d) -> {}
            case Pair(B b1, C c) -> {}
        }
    }

    void capturedGenericSelector(List<? extends Both<S1, S2>> xs) {
        switch (xs.get(0)) {
        //~^ J22002 multi-param-generic-record-missing
            case Pair(A a, C c) -> {}
            case Pair(A a, D d) -> {}
            case Pair(B b1, C c) -> {}
        }
    }

    void capturedRecordSelector(List<? extends Pair<S1, S2>> xs) {
        switch (xs.get(0)) {
        //~^ J22002 multi-param-generic-record-missing
            case Pair(A a, C c) -> {}
            case Pair(A a, D d) -> {}
            case Pair(B b1, C c) -> {}
        }
    }
}
