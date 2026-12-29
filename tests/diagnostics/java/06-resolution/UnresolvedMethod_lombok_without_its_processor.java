//! verdict: javac 27.0.1.1 reject h=991f68a2709025cf compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@18:16
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/Getter.java =====
package lombok;
public @interface Getter { AccessLevel value() default AccessLevel.PUBLIC; }
// ===== file: p/Plain.java =====
package p;

import lombok.Getter;

@Getter
public class Plain {
    private int size;

    int f() {
        return getSize();
//~^ J06005 lombok-annotation-without-its-processor
    }
}
