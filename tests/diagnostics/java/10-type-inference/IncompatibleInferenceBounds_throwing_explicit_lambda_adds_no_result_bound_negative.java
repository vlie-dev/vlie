//! tests: J10002 throwing-explicit-lambda-adds-no-result-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bf44645e58993509
// The explicitly typed lambda's block has no result expression and can't
// complete normally, so it is compatible with `Filter`'s `boolean` result and
// adds no constraint from it (JLS 15.27.2, 18.2.1); `R` is the raw `Ty`
// (spoon's `FilterTest`).
import java.util.List;

class ThrowingExplicitLambdaAddsNoResultBound {
    interface El {}

    interface Ty<T> extends El {}

    interface Filter<T extends El> {
        boolean matches(T element);
    }

    interface Query {
        <R extends El> Query select(Filter<R> filter);

        <R> List<R> list();
    }

    int count;

    @SuppressWarnings("rawtypes")
    void select(Query root) {
        root.select((Ty element) -> {
            count++;
            throw new ClassCastException("TEST");
        }).list();
    }
}
