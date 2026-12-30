//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=82d413ca5a64959c compiler.err.var.might.not.have.been.initialized@27:1 compiler.err.var.might.not.have.been.initialized@39:1
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/NoArgsConstructor.java =====
package lombok;
public @interface NoArgsConstructor {
    String staticName() default "";
    AccessLevel access() default AccessLevel.PUBLIC;
    boolean force() default false;
}
// ===== file: lombok/Value.java =====
package lombok;
public @interface Value { String staticConstructor() default ""; }
// ===== file: p/NoArgs.java =====
package p;

import lombok.NoArgsConstructor;
import lombok.Value;

// Lombok's no-argument constructor assigns no field, so a blank final field
// is unassigned at its end, which javac reports once at the annotation.
@NoArgsConstructor
//~^ J21001 lombok-no-args-constructor-leaves-final-unassigned
class NoArgs {
    private final int a;
    private final String b;
    private int c;
    private final int d = 1;
}

// `@Value` makes the field final, and the no-argument constructor leaves it
// unassigned.
@Value
@NoArgsConstructor
//~^ J21001 lombok-no-args-constructor-leaves-final-unassigned
class Valued {
    int a;
}
