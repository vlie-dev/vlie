//! tests: J11003 inherited-library-member-shadows-static-import
//! verdict: javac 27.0.1.1 reject h=25de89bc54fc2c52 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@24:29
// ===== file: classpath/base/a/Base.java =====
package a;

public class Base {
    protected static String format(String message, Object expected, Object actual) {
        return message;
    }
}
// ===== file: b/Use.java =====
package b;

import static java.lang.String.format;

import java.util.Locale;

// Condition: the class-file superclass `a.Base` declares a protected
// `format`, which `b.Use` inherits, so it shadows the static import of
// `String.format` (JLS 6.4.1) and is the only candidate, and `Locale.ROOT`
// doesn't convert to its `String` parameter.
class Use extends a.Base {
    String f() {
        return format(Locale.ROOT, "%s", "x");
//                    ^ J11003 inherited-library-member-shadows-static-import
    }
}
