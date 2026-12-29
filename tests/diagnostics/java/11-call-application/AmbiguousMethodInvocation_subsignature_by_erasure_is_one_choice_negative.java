//! tests: J11006 subsignature-by-erasure-is-one-choice
//! expect: none
//! verdict: javac 27.0.1.1 accept h=40b52ca4cf58c055
// `K` inherits `m(List)` and `<T> m(List<T>)`. The raw signature is the
// erasure of the generic one, so the two are override-equivalent (JLS 8.4.2)
// and one choice among abstract methods (JLS 15.12.2.5), not an ambiguity.
import java.util.ArrayList;
import java.util.List;

class SubsignatureByErasure {
    @SuppressWarnings("rawtypes")
    interface I {
        void m(List list);
    }

    interface J {
        <T> void m(List<T> list);
    }

    interface K extends I, J {}

    void use(K k) {
        k.m(new ArrayList<String>());
    }
}
