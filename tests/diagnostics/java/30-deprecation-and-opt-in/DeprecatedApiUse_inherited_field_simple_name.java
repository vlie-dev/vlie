//! tests: J30002 inherited-field-simple-name
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=149f6ef10da0c90b compiler.warn.has.been.deprecated@24:20 compiler.warn.has.been.deprecated@26:20
// ===== file: lib/Base.java =====
package lib;

public class Base {
    @Deprecated
    protected static final Object logger = new Object();

    @Deprecated
    public static final String KEY = "k";

    protected static final String FRESH = "f";
}
// ===== file: Sub.java =====
// A deprecated field a class inherits, read by its simple name, is a use
// javac's `Attr.visitIdent` checks as a qualified read; a field that isn't
// deprecated is not.
import lib.Base;

class Sub extends Base {
    void m() {
        Object a = logger;
//                 ^ J30002 inherited-field-simple-name
        String b = KEY;
//                 ^ J30002 inherited-field-simple-name
        String c = FRESH;
    }
}
