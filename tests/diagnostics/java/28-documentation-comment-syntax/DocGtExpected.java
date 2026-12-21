//! tests: J28003 type-parameter-name-unclosed
//! xlint: -Xdoclint
//! verdict: javac 25.0.5 reject h=3d0aff7d7e99a316 compiler.err.dc.gt.expected@8:17 compiler.warn.dc.missing.param@10:14
/** Checks. */
interface Checks {
    /**
     * Doc.
     * @param <T the type */
    //~^ J28003 type-parameter-name-unclosed
    <T> void run();
    //~^ J28022 undocumented-parameter
}
