//! tests: J28022 undocumented-parameter
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=8c8d12cb06d330c4 compiler.warn.dc.missing.param@5:1 compiler.warn.dc.missing.param@11:14 compiler.warn.dc.missing.param@11:14 compiler.warn.dc.missing.param@16:5
/** Checks. */
interface Checks<T> {
//~^ J28022 undocumented-parameter
    /**
     * Doc.
     * @param x the x
     */
    <U> void run(int x, U y);
    //~^ J28022 undocumented-parameter
    //~^^ J28022 undocumented-parameter

    /** A point. */
    record Point(int x) { }
    //~^ J28022 undocumented-parameter
}
