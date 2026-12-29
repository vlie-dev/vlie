//! tests: J06005 lombok-host-cross-file
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=330b92d0c8c1e154
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/Getter.java =====
package lombok;
public @interface Getter { AccessLevel value() default AccessLevel.PUBLIC; boolean lazy() default false; }
// ===== file: p/Container.java =====
package p;

import lombok.Getter;

@Getter
class Container {
    private final String label = "container";

    @Getter
    static class Nested {
        private final int count = 1;
    }
}
// ===== file: p/Reader.java =====
package p;

class Reader {
    int read(Container container, Container.Nested nested) {
        return container.getLabel().length() + nested.getCount();
    }
}
