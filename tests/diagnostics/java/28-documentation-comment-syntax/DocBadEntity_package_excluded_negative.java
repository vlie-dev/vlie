//! tests: J28001 ampersand-starts-no-entity
//! tests: J28019 declaration-without-comment
//! tests: J28028 return-on-no-value
//! expect: none
//! options: -Xdoclint:all -Xdoclint/package:p.*,-p.excluded
//! verdict: javac 27.0.1.1 accept h=e830c9233748d743
package p.excluded;
/** Doc. */
interface DocBadEntity_package_excluded_negative {
    /** Fish & chips. */
    void syntax();
    void missing();
    /** Doc.
     * @return an impossible value
     */
    void reference();
}
