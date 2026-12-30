//! verdict: javac 27.0.1.1 reject h=03043863999384c7 compiler.err.ref.ambiguous@34:10
// `K` inherits the abstract `m(T)` of `I<String>` and `m(String)` of `J`. For
// `K` both take a `String` and are override-equivalent, so neither is more
// specific than the other, but javac merges abstract methods only when their
// declared erasures, `m(Object)` and `m(String)`, are the same, so the call is
// ambiguous (JLS 15.12.2.5). Near miss: `L` inherits `m(List)` and `<T>
// m(List<T>)`, of one erasure, and the call is one choice.
import java.util.ArrayList;
import java.util.List;

class AbstractMethodsOfOtherErasures {
    interface I<T> {
        void m(T t);
    }

    interface J {
        void m(String s);
    }

    interface K extends I<String>, J {}

    @SuppressWarnings("rawtypes")
    interface Raw {
        void m(List list);
    }

    interface Generic {
        <T> void m(List<T> list);
    }

    interface L extends Raw, Generic {}

    void use(K k, L l) {
        k.m("x");
//       ^ J11006 abstract-methods-of-other-erasures
        l.m(new ArrayList<String>());
    }
}
