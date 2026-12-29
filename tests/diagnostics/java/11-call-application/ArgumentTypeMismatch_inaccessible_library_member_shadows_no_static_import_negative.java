//! tests: J11003 inaccessible-library-member-shadows-no-static-import
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c3122e1cc568ee06
// ===== file: classpath/base/a/Base.java =====
package a;

public class Base {
    static String format(String message, Object expected, Object actual) {
        return message;
    }
}
// ===== file: b/Use.java =====
package b;

import static java.lang.String.format;

import java.util.Locale;

// Condition: the class-file superclass `a.Base` declares a package-private
// `format`, which `b.Use` doesn't inherit from another package (JLS 8.4.8),
// so it is no member of `Use` and shadows nothing: the bare `format(...)`
// reaches the static import of `String.format`, as JUnit 4's package-private
// `Assert.format` leaves elasticsearch's tests calling `String.format`.
class Use extends a.Base {
    String f() {
        return format(Locale.ROOT, "%s", "x");
    }
}
