//! tests: J28001 ampersand-starts-no-entity
//! expect: none
//! options: -Xdoclint:all/protected
//! verdict: javac 27.0.1.1 accept h=cac2dfaf3793a2b2
// doclint at `protected` checks no private declaration's comment, and
// Vlie, which doesn't tell a comment's access apart, reports a group only
// where javac checks every declaration.
class DocBadEntity_build_doclint_narrower_access_negative {
    /** Fish & chips. */
    private int a;
}
