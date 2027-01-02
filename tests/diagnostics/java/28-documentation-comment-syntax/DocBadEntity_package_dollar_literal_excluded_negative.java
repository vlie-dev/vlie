//! tests: J28001 ampersand-starts-no-entity
//! expect: none
//! options: -Xdoclint:syntax -Xdoclint/package:p$
//! verdict: javac 27.0.1.1 accept h=a19caca64be97cb8
package p$;
/** Fish & chips. */
interface DocBadEntity_package_dollar_literal_excluded_negative {}
