//! tests: J28021 tags-without-description
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=8af0c35bf1bc4baf compiler.warn.dc.empty.main.description@6:9 compiler.warn.dc.empty.main.description@11:8
/** Checks. */
interface Checks {
    /** @since 1 */
    //~^ J28021 tags-without-description
    int A = 1;

    /**
     * @param x the x
     */
    //~^^ J28021 tags-without-description
    void run(int x);
}
