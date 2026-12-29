//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=1d0016ad0ac1dfe4 compiler.err.var.might.already.be.assigned@22:1
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/AllArgsConstructor.java =====
package lombok;
public @interface AllArgsConstructor {
    String staticName() default "";
    AccessLevel access() default AccessLevel.PUBLIC;
}
// ===== file: p/Twice.java =====
package p;

import lombok.AllArgsConstructor;

// The initializer block assigns the blank final field before the
// constructor Lombok writes assigns it again.
@AllArgsConstructor
//~^ J21002 lombok-constructor-assigns-a-field-an-initializer-assigned
class Twice {
    private final int a;
    { a = 1; }
}
