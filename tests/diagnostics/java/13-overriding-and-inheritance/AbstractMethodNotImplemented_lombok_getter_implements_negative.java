//! tests: J13008 lombok-getter-implements-interface-method
//! processors: lombok
//! expect: none
//! verdict: javac 25.0.5 accept h=3721643ec4bc6da5
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/Getter.java =====
package lombok;
public @interface Getter { AccessLevel value() default AccessLevel.PUBLIC; }
// ===== file: p/Named.java =====
package p;

public interface Named {
    String getName();
}
// ===== file: p/Foo.java =====
package p;

import lombok.Getter;

@Getter
public class Foo implements Named {
    private String name;
}
