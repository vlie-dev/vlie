//! tests: J28001 ampersand-starts-no-entity
//! options: -Xdoclint:all -Xdoclint:-missing
//! verdict: javac 27.0.1.1 reject h=7f7bd5856d3d22ae compiler.err.dc.bad.entity@9:14 compiler.err.dc.bad.entity@13:15
// The build's `-Xdoclint` options turn doclint's groups on as javac's
// `Messages.Options` reads them: `all` turns the syntax group on for every
// declaration, and `-missing` turns the missing group off, so the class's
// missing comments are no finding.
public class DocBadEntity_build_doclint_options {
    /** Fish & chips. */
    //~^ J28001 ampersand-starts-no-entity
    public int a;

    /** Bread & butter. */
    //~^ J28001 ampersand-starts-no-entity
    private int b;

    public void undocumented() {}
}
