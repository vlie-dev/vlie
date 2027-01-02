//! tests: J22002 generic-and-local-selectors-clean
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b2a2d317040ab29c
import java.util.List;

sealed interface S permits A, B {}
interface Extra {}
final class A implements S, Extra {}
final class B implements S {}

sealed interface TwoA permits Shared, LeafA {}
sealed interface TwoB permits Shared, LeafB {}
final class Shared implements TwoA, TwoB {}
non-sealed interface LeafA extends TwoA {}
non-sealed interface LeafB extends TwoB {}

record Box<T>(T value) {}

class T {
    <U extends Integer> void legacyBoxedTypeVar(U u) {
        switch (u) {}
    }

    void legacyCapturedBox(List<? extends Integer> list) {
        switch (list.get(0)) {}
    }

    <U extends Integer & Comparable<Integer>> void legacyBoxedIntersection(U u) {
        switch (u) {}
    }

    void legacyLocalEnum() {
        enum LocalEnum { P, Q }
        LocalEnum e = LocalEnum.P;
        switch (e) { case P -> {} }
    }

    void localClassCovered() {
        class Local {}
        Local l = new Local();
        switch (l) { case Local x -> {} }
    }

    void localEnumCovered() {
        enum LocalEnum { P, Q }
        LocalEnum e = LocalEnum.P;
        switch (e) { case null -> {} case P -> {} case Q -> {} }
    }

    void localRecordCovered() {
        record LocalRec(S s) {}
        LocalRec r = new LocalRec(new A());
        switch (r) { case LocalRec(A a) -> {} case LocalRec(B b) -> {} }
    }

    void anonymousCovered() {
        var anon = new Object() {};
        switch (anon) { case Object o -> {} }
    }

    <U extends S & Extra> void multiBoundFilteredCovered(U u) {
        switch (u) { case A a -> {} }
    }

    <U extends TwoA & TwoB> void twoSealedCoveredViaSecondBound(U u) {
        switch (u) { case Shared s -> {} case LeafB b -> {} }
    }

    <U extends S & Extra> void recordMultiBoundCovered(Box<U> b) {
        switch (b) { case Box(A a) -> {} }
    }

    <U extends S & Extra> String normalCompletionPatternScope(Object o, U u) {
        if (!(o instanceof String s)) {
            switch (u) {
                case A a -> { return "a"; }
            }
        }
        return s;
    }
}
