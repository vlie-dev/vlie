//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=e1da4cad1961f1ea compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@24:9
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/Setter.java =====
package lombok;
public @interface Setter { AccessLevel value() default AccessLevel.PUBLIC; }
// ===== file: p/Fixed.java =====
package p;

import lombok.Setter;

@Setter
public class Fixed {
    private final int limit = 1;
    private int used;

    void f() {
        setUsed(1);
        setLimit(2);
//~^ J06005 lombok-no-setter-for-a-final-field
    }
}
