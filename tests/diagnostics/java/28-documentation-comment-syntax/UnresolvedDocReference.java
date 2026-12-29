//! tests: J28023 reference-names-nothing
//! tests: J28023 signature-matches-no-method
//! tests: J28023 primitive-reference
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=721287dbd2be94e1 compiler.err.dc.ref.not.found@9:21 compiler.err.dc.ref.not.found@12:23 compiler.err.dc.ref.not.found@16:23 compiler.err.dc.ref.not.found@20:23 compiler.err.dc.ref.not.found@24:23 compiler.err.dc.ref.not.found@28:23 compiler.err.dc.ref.not.found@32:23 compiler.err.dc.ref.not.found@36:23 compiler.err.dc.ref.not.found@40:23 compiler.err.dc.ref.not.found@44:23 compiler.err.dc.ref.not.found@49:13 compiler.err.dc.ref.not.found@57:8 compiler.err.dc.ref.not.found@63:27 compiler.err.dc.ref.not.found@67:33
import java.util.List;
import java.util.Map;

/** Holds 😀 {@link Missing}. */
//~^ J28023 reference-names-nothing
interface UnresolvedDocReference<T> {
    /** Field. {@link #nope} */
    //~^ J28023 reference-names-nothing
    int A = 1;

    /** Field. {@link Entry} */
    //~^ J28023 reference-names-nothing
    int B = 1;

    /** Field. {@link java.nothing} */
    //~^ J28023 reference-names-nothing
    int C = 1;

    /** Field. {@link List#add(int)} */
    //~^ J28023 signature-matches-no-method
    int D = 1;

    /** Field. {@link #g(Object)} */
    //~^ J28023 signature-matches-no-method
    int E = 1;

    /** Field. {@link int} */
    //~^ J28023 primitive-reference
    int F = 1;

    /** Field. {@link Map.Entry#getKey(int)} */
    //~^ J28023 signature-matches-no-method
    int G = 1;

    /** Field. {@link UnresolvedDocReference#hashCode} */
    //~^ J28023 reference-names-nothing
    int H = 1;

    /** Field. {@link List<Nope>} */
    //~^ J28023 reference-names-nothing
    int I = 1;

    /** Field.
     * @see Nope */
    //~^ J28023 reference-names-nothing
    int J = 1;

    /**
     * Runs.
     * @param <N> the n
     * @param n the n
     * @throws Nope when it fails */
    //~^ J28023 reference-names-nothing
    <N extends Number> void g(N n);

    /** Holds. */
    class Inner {
        /** Field. {@link UnresolvedDocReference.Inner#g} */
        //~^ J28023 reference-names-nothing
        int a;

        /** Field. {@inheritDoc Nope} */
        //~^ J28023 reference-names-nothing
        int b;
    }
}
