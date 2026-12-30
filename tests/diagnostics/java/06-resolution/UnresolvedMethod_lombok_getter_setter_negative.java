//! tests: J06005 lombok-accessor-resolves
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1bef03322edf3c40
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/Getter.java =====
package lombok;
public @interface Getter { AccessLevel value() default AccessLevel.PUBLIC; }
// ===== file: lombok/Setter.java =====
package lombok;
public @interface Setter { AccessLevel value() default AccessLevel.PUBLIC; }
// ===== file: p/Counter.java =====
package p;

import lombok.AccessLevel;
import lombok.Getter;
import lombok.Setter;

@Getter
@Setter
public class Counter {
    private int count;
    private boolean active;
    private boolean isOpen;
    private Boolean boxed;
    @Setter(AccessLevel.PROTECTED) private long stamp;
    private final String name = "n";

    static int read(Counter c) {
        c.setCount(c.getCount() + 1);
        c.setActive(!c.isActive());
        c.setOpen(c.isOpen());
        c.setBoxed(c.getBoxed());
        c.setStamp(c.getStamp());
        return c.getName().length();
    }
}
