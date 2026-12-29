//! tests: J11006 abstract-generic-methods-most-specific-return
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6ab3c4b0c52c1e21
// `K` inherits the abstract `<T> List<T> m(T)` of `I` and `<U> Collection<U>
// m(U)` of `J`, and `R` the abstract `<T> T n()` of `P` and `<U> U n()` of
// `Q`. Each pair has one signature once `U` is renamed `T` (JLS 8.4.4), so
// the abstract method whose return type, read with that renaming, is a
// subtype of the other's is the choice (JLS 15.12.2.5): `I`'s `m`, and
// either `n`.
import java.util.Collection;
import java.util.List;

class AbstractGenericMethodsMostSpecificReturn {
    interface I {
        <T> List<T> m(T t);
    }

    interface J {
        <U> Collection<U> m(U u);
    }

    interface K extends I, J {}

    interface P {
        <T> T n();
    }

    interface Q {
        <U> U n();
    }

    interface R extends P, Q {}

    void use(K k, R r) {
        List<String> list = k.m("x");
        String s = r.n();
    }
}
