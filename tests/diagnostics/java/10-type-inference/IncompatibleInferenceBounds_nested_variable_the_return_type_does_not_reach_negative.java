//! tests: J10002 nested-variable-the-return-type-does-not-reach
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a4b36c582cde139c
// `keep`'s `E` and the diamond's variable are reached by nothing `keep`
// returns, so the nested context joins each `take` candidate minimized to `R`
// (javac's `InferenceContext.min`): only `take(String)` applies, and `E`,
// bounded by itself alone, can't reject it (JLS 18.5.2, REQ-5830).
import java.util.ArrayList;
import java.util.List;

class NestedVariableTheReturnTypeDoesNotReach {
    static <R, E extends Comparable<E>> R keep(R value, List<? extends E> keys) {
        return value;
    }

    static void take(String value) {}

    static void take(Integer value) {}

    void use() {
        take(keep("a", new ArrayList<>()));
    }
}
