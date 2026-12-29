//! tests: J15028 plugin-constant-variable
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4f742ed86ce4d992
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
// ===== file: p/Named.java =====
package p;
public @interface Named { String value(); }
// ===== file: p/FooBean.java =====
package p;

import lombok.experimental.FieldNameConstants;

@FieldNameConstants
class FooBean {
    @Named(Fields.name)
    private String name;
    private String other = "x";

    static int kind(String s) {
        switch (s) {
            case Fields.name:
                return 1;
            case Fields.other:
                return 2;
            case "x":
                return 3;
            default:
                return 0;
        }
    }
}
