//! tests: J28023 module-type-in-scope
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=a80f1107016251a5 compiler.err.dc.ref.not.found@11:11 compiler.err.dc.ref.not.found@11:40 compiler.err.dc.ref.not.found@12:11
import java.util.List;
import java.util.logging.Logger;

/**
 * {@link java.base/String}, {@link java.base/List},
 * {@link java.base/String#length()}, {@link java.base/Thread.State#NEW} and
 * {@link java.logging/Logger}.
 * {@link java.logging/String}, {@link java.base/Logger} and
 * {@link java.base/Map}.
 */
//~^^^ J28023 module-type-in-scope
//~^^^^ J28023 module-type-in-scope
//~^^^^ J28023 module-type-in-scope
class Scope {}
