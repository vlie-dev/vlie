//! tests: J15016 lint-turned-off-by-the-build
//! options: -Xlint:-dep-ann
//! expect: none
//! verdict: javac 25.0.5 accept h=4fd72fdb47677489
/** @deprecated use Next */
class Old {
    /** @deprecated use run */
    void go() {}
}
