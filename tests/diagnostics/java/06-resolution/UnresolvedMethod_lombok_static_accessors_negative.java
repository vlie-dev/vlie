//! tests: J06005 lombok-static-field-accessors-are-static
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f58ce1b1f7152f95
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/Getter.java =====
package lombok;
public @interface Getter { AccessLevel value() default AccessLevel.PUBLIC; boolean lazy() default false; }
// ===== file: lombok/Setter.java =====
package lombok;
public @interface Setter { AccessLevel value() default AccessLevel.PUBLIC; }
// ===== file: lombok/experimental/Accessors.java =====
package lombok.experimental;
public @interface Accessors {
    boolean fluent() default false;
    boolean chain() default false;
    boolean makeFinal() default false;
    String[] prefix() default {};
}
// ===== file: p/Registry.java =====
package p;

import lombok.Getter;
import lombok.Setter;
import lombok.experimental.Accessors;

@Accessors(chain = true)
public class Registry {
    @Getter @Setter private static int count;
    @Getter(lazy = true) private static final String banner = "registry";
    @Setter private int size;

    static int read() {
        Registry.setCount(Registry.getCount() + 1);
        new Registry().setSize(1).setSize(2);
        return getBanner().length();
    }
}
