//! tests: J30001 enum-constant-in-annotation-value
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=a8716fada13f0301 compiler.warn.has.been.deprecated.for.removal@33:27 compiler.warn.has.been.deprecated@33:40 compiler.warn.has.been.deprecated.for.removal@33:75
// An element value names a field or an enum constant, which javac's
// `Annotate` attributes as an expression and checks like any other use:
// jetty's `@DisabledOnJre({JRE.JAVA_14, JRE.JAVA_15})` is the shape.
// ===== file: p/Jre.java =====
package p;

public enum Jre {
    @Deprecated(forRemoval = true) JAVA_14,
    @Deprecated JAVA_15,
    JAVA_25;

    @Deprecated(forRemoval = true)
    public static final String OLDEST = "14";
}
// ===== file: p/Disabled.java =====
package p;

public @interface Disabled {
    Jre[] value();

    String since() default "";
}
// ===== file: q/Use.java =====
package q;

import p.Disabled;
import p.Jre;

class Use {
    @Disabled(value = {Jre.JAVA_14, Jre.JAVA_15, Jre.JAVA_25}, since = Jre.OLDEST)
    //                    ^^^^^^^^ J30001 enum-constant-in-annotation-value
    //                                 ^^^^^^^^ J30002 enum-constant-in-annotation-value
    //                                                                    ^^^^^^^ J30001 enum-constant-in-annotation-value
    void run() {}
}
