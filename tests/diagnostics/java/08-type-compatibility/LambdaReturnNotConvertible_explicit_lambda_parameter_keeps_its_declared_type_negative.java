//! tests: J08009 explicit-lambda-parameter-keeps-its-declared-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=06bb5242006173d0
// An explicitly typed lambda's parameter keeps its declared type `Unit` in the
// body whatever the function type's parameter is, here `JUnit`, so `decls()`
// is `Unit`'s, a `List<? extends Tree>` (JLS 15.27.1, 15.27.3; error-prone's
// `TemplateIntegrationTest`).
import java.util.List;
import java.util.function.Function;

class ExplicitLambdaParameterKeepsItsDeclaredType {
    interface Tree {}

    static class JTree implements Tree {}

    interface Unit {
        List<? extends Tree> decls();
    }

    static class JUnit implements Unit {
        public List<JTree> decls() {
            return null;
        }
    }

    static class Fluent<E> {
        static <E> Fluent<E> from(Iterable<E> iterable) {
            return new Fluent<>();
        }

        <T> Fluent<T> concat(Function<? super E, ? extends Iterable<? extends T>> function) {
            return new Fluent<>();
        }

        <T> Fluent<T> filter(Class<T> type) {
            return new Fluent<>();
        }
    }

    void expression(List<JUnit> units) {
        Fluent.from(units).concat((Unit input) -> input.decls()).filter(String.class);
    }

    void block(List<JUnit> units) {
        Fluent.from(units).concat((Unit input) -> {
            return input.decls();
        }).filter(String.class);
    }
}
