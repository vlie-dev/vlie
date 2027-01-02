//! tests: J28001 ampersand-starts-no-entity
//! options: -Xdoclint:syntax -Xdoclint/package:p.selected
//! verdict: javac 27.0.1.1 reject h=8c2f329ac3a237d1 compiler.err.dc.bad.entity@5:10
package p.\u0073elected;
/** Fish & chips. */
//~^ J28001 ampersand-starts-no-entity
interface DocBadEntity_package_unicode_included {}
