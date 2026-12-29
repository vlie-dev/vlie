//! tests: J28023 module-type-in-scope-before-javac-27
//! release: 25
//! options: -Xdoclint:reference
//! verdict: javac 25.0.5 reject h=f11539ae23729e67 compiler.err.dc.ref.not.found@8:11 compiler.err.dc.ref.not.found@8:37
import java.util.List;

/**
 * {@link java.base/String}, {@link java.base/List} and
 * {@link java.base/java.lang.String}.
 */
//~^^^ J28023 module-type-in-scope-before-javac-27
//~^^^^ J28023 module-type-in-scope-before-javac-27
class Scope {}
