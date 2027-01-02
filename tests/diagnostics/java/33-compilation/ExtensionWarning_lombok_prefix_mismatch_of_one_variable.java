//! tests: J33060 lombok-accessors-prefix-mismatch
//! processors: lombok
//! verdict: javac 27.0.1.1 accept h=76f5a025dadb0817 compiler.warn.proc.messager@27:9 compiler.warn.proc.messager@30:9
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/Getter.java =====
package lombok;
public @interface Getter { AccessLevel value() default AccessLevel.PUBLIC; }
// ===== file: lombok/experimental/Accessors.java =====
package lombok.experimental;
public @interface Accessors { boolean fluent() default false; boolean chain() default false; String[] prefix() default {}; }
// ===== file: p/Variables.java =====
package p;

import lombok.Getter;
import lombok.experimental.Accessors;

// Lombok reports each variable of a declaration apart, at its own name.
@Accessors(prefix = "m")
@Getter
class Variables {
    private int mOne,
        two;
//~^ J33060 lombok-accessors-prefix-mismatch
    private int
        three,
//~^ J33060 lombok-accessors-prefix-mismatch
        mFour;
}
