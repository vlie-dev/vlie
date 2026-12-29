//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=68e698a128f853ea compiler.err.var.not.initialized.in.default.constructor@21:9
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/experimental/FieldDefaults.java =====
package lombok.experimental;
public @interface FieldDefaults { lombok.AccessLevel level() default lombok.AccessLevel.NONE; boolean makeFinal() default false; }
// ===== file: p/Defaults.java =====
package p;

import lombok.experimental.FieldDefaults;

// `makeFinal` makes the field final, and the default constructor leaves it
// unassigned.
@FieldDefaults(makeFinal = true)
class Defaults {
    int a;
//      ^ J21004 lombok-field-defaults-final-field-unassigned
}
