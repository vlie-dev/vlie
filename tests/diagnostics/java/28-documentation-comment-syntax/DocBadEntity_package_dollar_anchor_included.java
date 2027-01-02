//! tests: J28001 ampersand-starts-no-entity
//! options: -Xdoclint:syntax -Xdoclint/package:p$
//! verdict: javac 27.0.1.1 reject h=95ec4af4ad954202 compiler.err.dc.bad.entity@5:10
package p;
/** Fish & chips. */
//~^ J28001 ampersand-starts-no-entity
interface DocBadEntity_package_dollar_anchor_included {}
