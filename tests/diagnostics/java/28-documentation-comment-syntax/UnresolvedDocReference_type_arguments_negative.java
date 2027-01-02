//! tests: J28023 type-arguments-fit
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 accept h=cfbb96feccd433e0
/** Holds. */
class Negative {
    /** {@link Two<String,Integer>.In} {@link Two<String,Integer>.In#q} {@link Two.In} */
    int qualifier;

    /** {@link Two<?,? extends Missing>.In} {@link Two<int[],Integer>#in} */
    int wildcard;

    /** {@link #take(Two<String,Integer>.In)} */
    int parameter;

    void take(Two<String, Integer>.In in) {}

    static class Two<X, Y> {
        int in;

        class In {
            int q;
        }
    }
}
