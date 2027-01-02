//! tests: J28001 ampersand-starts-no-entity
//! options: -Xdoclint:syntax -Xdoclint/package:p.*,-p.child$
//! verdict: javac 27.0.1.1 reject h=c7654736e4074467 compiler.err.dc.bad.entity@5:10
package p.child$;
/** Fish & chips. */
//~^ J28001 ampersand-starts-no-entity
interface DocBadEntity_package_dollar_descendant_included {}
