//! tests: J21006 lombok-field-defaults-make-a-field-final
//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=fa6242537b199154 compiler.err.cant.assign.val.to.var@27:9
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/experimental/FieldDefaults.java =====
package lombok.experimental;
public @interface FieldDefaults { lombok.AccessLevel level() default lombok.AccessLevel.NONE; boolean makeFinal() default false; }
// ===== file: lombok/experimental/NonFinal.java =====
package lombok.experimental;
public @interface NonFinal {}
// ===== file: p/Fd.java =====
package p;

import lombok.AccessLevel;
import lombok.experimental.FieldDefaults;
import lombok.experimental.NonFinal;

@FieldDefaults(level = AccessLevel.PRIVATE, makeFinal = true)
class Fd {
    int a = 1;
    @NonFinal int b;

    void change() {
        b = 2;
        a = 3;
//~^ J21006 lombok-field-defaults-make-a-field-final
    }
}
