//! tests: J21001 lombok-constructor-assigns-its-fields
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7ecf2d97e2623f05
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
// ===== file: p/Forced.java =====
package p;

import lombok.NoArgsConstructor;

// `force = true` gives each field its default value.
@NoArgsConstructor(force = true)
class Forced {
    private final int a;
    private final String b;
}
// ===== file: p/Required.java =====
package p;

import lombok.RequiredArgsConstructor;

// The required-arguments constructor assigns every blank final field.
@RequiredArgsConstructor
class Required {
    private final int a;
    private int c;
}
// ===== file: p/All.java =====
package p;

import lombok.AllArgsConstructor;
import lombok.NoArgsConstructor;

// The all-arguments constructor assigns every field, and the no-argument
// one finds the blank final field assigned by the initializer block.
@AllArgsConstructor(staticName = "of")
class All {
    private final int a;
    private int c;

    @NoArgsConstructor
    static class Initialized {
        private final int a;
        { a = 1; }
    }
}
