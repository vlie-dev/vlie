//! tests: J28001 ampersand-starts-no-entity
//! tests: J28019 declaration-without-comment
//! tests: J28028 return-on-no-value
//! options: -Xdoclint:all -Xdoclint/package:p.*,-p.excluded
//! verdict: javac 27.0.1.1 reject h=d9764cd9b9f70b91 compiler.err.dc.bad.entity@9:14 compiler.warn.dc.missing.comment@12:10 compiler.err.dc.invalid.return@15:8
package p.selected;
/** Doc. */
interface DocBadEntity_package_included {
    /** Fish & chips. */
    //~^ J28001 ampersand-starts-no-entity
    void syntax();
    void missing();
    //~^ J28019 declaration-without-comment
    /** Doc.
     * @return an impossible value
     */
    void reference();
    //~^^^ J28028 return-on-no-value
}
