//! options: -Xlint:all,-deprecation -Xlint:none
//! release: 8
//! verdict: javac 27.0.1.1 accept h=774e7435bcb87e23 compiler.warn.missing.deprecated.annotation@8:1 compiler.warn.missing.deprecated.annotation@11:10
// `-Xlint:all` wins over `-Xlint:none`, and removing another category
// leaves `dep-ann` on below release 9; `-Xlint:none` still turns the
// `options` warnings off.
/** @deprecated use Next */
class Old {
//~^ J15016 lint-all-wins-over-none
    /** @deprecated use run */
    void go() {}
    //~^ J15016 lint-all-wins-over-none
}
