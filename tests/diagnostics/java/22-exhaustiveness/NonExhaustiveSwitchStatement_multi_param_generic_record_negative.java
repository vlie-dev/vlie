//! expect: none
//! tests: J22002 multi-param-generic-record-covered
//! verdict: javac 27.0.1.1 accept h=d1d2277d93d81ee8

import java.util.List;

class NonExhaustiveSwitchStatementMultiParamGenericRecordNegative {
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
            case Pair(A a, C c) -> {}
            case Pair(A a, D d) -> {}
            case Pair(B b1, C c) -> {}
            case Pair(B b1, D d) -> {}
        }
    }

    void capturedGenericSelector(List<? extends Both<S1, S2>> xs) {
        switch (xs.get(0)) {
            case Pair(A a, C c) -> {}
            case Pair(A a, D d) -> {}
            case Pair(B b1, C c) -> {}
            case Pair(B b1, D d) -> {}
        }
    }

    void capturedRecordSelector(List<? extends Pair<S1, S2>> xs) {
        switch (xs.get(0)) {
            case Pair(A a, C c) -> {}
            case Pair(A a, D d) -> {}
            case Pair(B b1, C c) -> {}
            case Pair(B b1, D d) -> {}
        }
    }
}
