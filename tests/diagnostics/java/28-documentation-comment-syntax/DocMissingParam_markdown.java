//! tests: J28022 markdown-undocumented-parameter
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=5c729b29b50bceb9 compiler.warn.dc.missing.param@8:10
/// Checks.
interface Checks {
    /// Doc.
    /// @param x the x
    void run(int x, int y);
    //~^ J28022 markdown-undocumented-parameter

    /// Doc.
    ///
    /// @param x the x
    /// @param y the y
    void both(int x, int y);
}
