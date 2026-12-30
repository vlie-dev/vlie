//! tests: J28021 markdown-tags-without-description
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 accept h=006121d054b6156b compiler.warn.dc.empty.main.description@6:9 compiler.warn.dc.empty.main.description@10:11
/// Checks.
interface Checks {
    /// @since 1
    //~^ J28021 markdown-tags-without-description
    int A = 1;

    ///   @param x the x
    //~^ J28021 markdown-tags-without-description
    void run(int x);
}
