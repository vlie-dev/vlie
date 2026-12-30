//! tests: J21004 lombok-constructor-replaces-the-default-one
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ec56e3f1054ea316
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/RequiredArgsConstructor.java =====
package lombok;
public @interface RequiredArgsConstructor {
    String staticName() default "";
    AccessLevel access() default AccessLevel.PUBLIC;
}
// ===== file: lombok/AllArgsConstructor.java =====
package lombok;
public @interface AllArgsConstructor {
    String staticName() default "";
    AccessLevel access() default AccessLevel.PUBLIC;
}
// ===== file: p/Required.java =====
package p;

import lombok.AllArgsConstructor;
import lombok.RequiredArgsConstructor;

// Lombok's constructor assigns each final field, and the class has no
// default constructor that would leave one unassigned.
@RequiredArgsConstructor
class Required {
    private final int a;
    private final String b;

    @AllArgsConstructor
    static class Nested {
        private final long c;
    }
}
