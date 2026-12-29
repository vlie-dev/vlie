//! tests: J06005 lombok-api-v1-method-return-types
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=72f3f5ace3c3b755
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/Builder.java =====
package lombok;
public @interface Builder {
    @interface Default {}
    String builderMethodName() default "builder";
    String buildMethodName() default "build";
    String builderClassName() default "";
    boolean toBuilder() default false;
    AccessLevel access() default AccessLevel.PUBLIC;
    String setterPrefix() default "";
}
// ===== file: p/LegacyFactory.java =====
package p;

import lombok.Builder;

class LegacyFactory {
    @Builder(builderMethodName = "numberBuilder", builderClassName = "NumberBuilder")
    static int number(int input) {
        return input;
    }

    @Builder(builderMethodName = "actionBuilder", builderClassName = "ActionBuilder")
    static void action(String text) {
    }
}
// ===== file: p/Use.java =====
package p;

// A legacy Java plugin reads the written primitive and void return types.
class Use {
    static int run() {
        LegacyFactory.actionBuilder().text("x").build();
        return LegacyFactory.numberBuilder().input(42).build();
    }
}
