//! tests: J22002 raw-generic-record-compound-selector
//! verdict: javac 27.0.1.1 reject h=708a3afe59acf5bb compiler.err.not.exhaustive.statement.details@13:9 compiler.err.not.exhaustive.statement.details@20:9 compiler.err.not.exhaustive.statement.details@29:9

import java.util.List;

sealed interface S permits A, B {}
final class A implements S {}
final class B implements S {}
record Box<T>(T v) {}

class RawGenericRecordCompoundSelectors {
    <U extends Box<S>> void typeParamBound(U u) {
        switch (u) {
            //~^ J22002 raw-generic-record-compound-selector
            case Box(A a) -> {}
        }
    }

    void capturedWildcard(List<? extends Box<S>> xs) {
        switch (xs.get(0)) {
            //~^ J22002 raw-generic-record-compound-selector
            case Box(A a) -> {}
        }
    }

    void localGenericRecord() {
        record LocalBox<T>(T v) {}
        LocalBox<S> lb = new LocalBox<>(new A());
        switch (lb) {
            //~^ J22002 raw-generic-record-compound-selector
            case LocalBox(A a) -> {}
        }
    }
}
