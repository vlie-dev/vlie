//! tests: J28001 ampersand-starts-no-entity
//! expect: none
//! options: -Xdoclint:syntax -Xdoclint/package:p$.*
//! verdict: javac 27.0.1.1 accept h=d46dc151a20ee5bf
package p$.child;
/** Fish & chips. */
interface DocBadEntity_package_dollar_descendant_excluded_negative {}
