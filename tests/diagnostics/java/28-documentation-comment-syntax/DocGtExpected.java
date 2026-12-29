//! tests: J28003 type-parameter-name-unclosed
//! xlint: -Xdoclint
//! varies: the method under an unclosed `@param` name has none
//! verdict: javac 27.0.1.1 reject h=3d0aff7d7e99a316 compiler.err.dc.gt.expected@9:17 compiler.warn.dc.missing.param@11:14
/** Checks. */
interface Checks {
    /**
     * Doc.
     * @param <T the type */
    //~^ J28003 type-parameter-name-unclosed
    <T> void run();
    //~^ J28022 undocumented-parameter
}
