//! tests: J28023 name-visible-in-module
//! tests: J28033 module-of-the-workspace
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 accept h=b858523f3f56f032

// ===== file: m/module-info.java =====
/** M. {@link java.logging/java.lang.String}
 * {@link java.logging/java.util.logging.Logger}
 * {@link java.logging/java.util.List#add(Object)}
 * {@link java.logging/java.util.logging}
 */
module m {
    requires java.logging;
    exports p;
}
// ===== file: m/p/A.java =====
package p;

/** A. */
public interface A {}
// ===== file: m/q/Hidden.java =====
package q;

/** Hidden. */
public interface Hidden {}
// ===== file: n/module-info.java =====
/** N. {@link m/p.A} {@link m/q.Hidden} */
module n { requires m; }
