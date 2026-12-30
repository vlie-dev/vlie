//! tests: J22004 plugin-constant-value
//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=940ead1452891e2b compiler.err.duplicate.case.label@39:13
// ===== file: p/lombok.config =====
lombok.fieldNameConstants.uppercase = true
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/experimental/FieldNameConstants.java =====
package lombok.experimental;
public @interface FieldNameConstants {
    lombok.AccessLevel level() default lombok.AccessLevel.PUBLIC;
    boolean asEnum() default false;
    String innerTypeName() default "";
    boolean onlyExplicitlyIncluded() default false;
}
// ===== file: p/Names.java =====
package p;

import lombok.experimental.FieldNameConstants;

@FieldNameConstants
class Names {
    private String someField;
    private String fooBar;
    private String foo_bar;

    static int kind(String s) {
        switch (s) {
            case Fields.SOME_FIELD:
                return 1;
            case Fields.FOO_BAR:
                return 2;
            case "foo_bar":
                return 3;
            case "someField":
//          ^^^^^^^^^^^^^^^^ J22004 plugin-constant-value
                return 4;
            default:
                return 0;
        }
    }
}
