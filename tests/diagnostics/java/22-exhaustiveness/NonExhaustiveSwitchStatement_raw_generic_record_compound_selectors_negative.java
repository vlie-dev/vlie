//! expect: none
//! tests: J22002 raw-generic-record-compound-selector-covered
//! verdict: javac 27.0.1.1 accept h=9b0fa9ead8648c21

import java.util.List;

sealed interface S permits A, B {}
final class A implements S {}
final class B implements S {}
record Box<T>(T v) {}

class RawGenericRecordCompoundSelectorsClean {
    <U extends Box<S>> void typeParamBound(U u) {
        switch (u) {
            case Box(A a) -> {}
            case Box(B b) -> {}
        }
    }

    void capturedWildcard(List<? extends Box<S>> xs) {
        switch (xs.get(0)) {
            case Box(A a) -> {}
            case Box(B b) -> {}
        }
    }

    void localGenericRecord() {
        record LocalBox<T>(T v) {}
        LocalBox<S> lb = new LocalBox<>(new A());
        switch (lb) {
            case LocalBox(A a) -> {}
            case LocalBox(B b) -> {}
        }
    }
}
