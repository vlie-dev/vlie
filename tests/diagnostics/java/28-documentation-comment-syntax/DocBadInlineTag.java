//! tests: J28002 inline-tag-as-block-tag
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=295f49b84b332b51 compiler.err.dc.bad.inline.tag@8:12 compiler.err.dc.bad.inline.tag@13:18
/** Checks. */
interface Checks {
    /**
     * Doc.
     * @code value */
    //~^ J28002 inline-tag-as-block-tag
    int A = 1;

    /** Doc.
     * @inheritDoc */
    //~^ J28002 inline-tag-as-block-tag
    void run();
}
