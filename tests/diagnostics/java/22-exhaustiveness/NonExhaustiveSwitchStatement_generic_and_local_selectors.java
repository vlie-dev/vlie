//! verdict: javac 27.0.1.1 reject h=c93faa6040078005 compiler.err.not.exhaustive.statement.details@11:9 compiler.err.not.exhaustive.statement.details@16:9 compiler.err.not.exhaustive.statement.details@21:9 compiler.err.not.exhaustive.statement.details@26:9 compiler.err.not.exhaustive.statement.details@31:9 compiler.err.not.exhaustive.statement.details@38:9 compiler.err.not.exhaustive.statement.details@45:9 compiler.err.not.exhaustive.statement.details@52:9 compiler.err.not.exhaustive.statement.details@58:9
import java.util.List;

sealed interface S permits A, B {}
interface Extra {}
final class A implements S, Extra {}
final class B implements S {}

class T {
    <U> void unbounded(U u) {
        switch (u) {}
//      ^^^^^^^^^^^^^ J22002 generic-selector-missing
    }

    <U extends String> void boundedString(U u) {
        switch (u) {}
//      ^^^^^^^^^^^^^ J22002 generic-selector-missing
    }

    void capturedWildcard(List<? extends String> list) {
        switch (list.get(0)) {}
//      ^^^^^^^^^^^^^^^^^^^^^^^ J22002 captured-selector-missing
    }

    <U extends S & Extra> void multiBoundMissing(U u) {
        switch (u) {}
//      ^^^^^^^^^^^^^ J22002 intersection-selector-missing
    }

    void castIntersectionMissing(Object o) {
        switch ((S & Extra) o) {}
//      ^^^^^^^^^^^^^^^^^^^^^^^^^ J22002 intersection-selector-missing
    }

    void localClassMissing() {
        class Local {}
        Local l = new Local();
        switch (l) {}
//      ^^^^^^^^^^^^^ J22002 local-selector-missing
    }

    void localEnumNullMissing() {
        enum LocalEnum { P, Q }
        LocalEnum e = LocalEnum.P;
        switch (e) { case null -> {} case P -> {} }
//      ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J22002 local-selector-missing
    }

    void localRecordMissing() {
        record LocalRec(S s) {}
        LocalRec r = new LocalRec(new A());
        switch (r) { case LocalRec(A a) -> {} }
//      ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J22002 local-selector-missing
    }

    void anonymousMissing() {
        var anon = new Object() {};
        switch (anon) {}
//      ^^^^^^^^^^^^^^^^ J22002 anonymous-selector-missing
    }
}
