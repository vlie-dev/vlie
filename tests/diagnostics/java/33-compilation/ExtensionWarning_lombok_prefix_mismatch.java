//! tests: J33060 lombok-accessors-prefix-mismatch
//! processors: lombok
//! verdict: javac 27.0.1.1 accept h=68bd0b2de68b27a3 compiler.warn.proc.messager@26:9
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
// ===== file: p/Prefixed.java =====
package p;

import lombok.Getter;
import lombok.experimental.Accessors;

@Accessors(prefix = "m")
@Getter
class Prefixed {
    int mCount;
    int other;
//~^ J33060 lombok-accessors-prefix-mismatch
}
