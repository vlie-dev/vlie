//! processors: lombok
//! verdict: javac 27.0.1.1 accept h=5fa0443603c7e6f7 compiler.warn.proc.messager@34:1 compiler.warn.proc.messager@40:1 compiler.warn.proc.messager@51:15
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/Data.java =====
package lombok;
public @interface Data { String staticConstructor() default ""; }
// ===== file: lombok/EqualsAndHashCode.java =====
package lombok;
public @interface EqualsAndHashCode { boolean callSuper() default false; }
// ===== file: lombok/ToString.java =====
package lombok;
public @interface ToString { boolean callSuper() default false; }
// ===== file: lombok/With.java =====
package lombok;
public @interface With { AccessLevel value() default AccessLevel.PUBLIC; }
// ===== file: p/S.java =====
package p;

import lombok.Data;
import lombok.EqualsAndHashCode;
import lombok.With;

class Base {
}

// equals and hashCode that skip a superclass's are a warning by default,
// unless callSuper says so; a @With field that is final and initialized
// gets no wither.
@Data
//~^ J33060 lombok-call-super-and-with-warnings
class Sub extends Base {
    int a;
}

@EqualsAndHashCode
//~^ J33060 lombok-call-super-and-with-warnings
class G extends Base {
}

@EqualsAndHashCode(callSuper = false)
class H extends Base {
}

class K {
    @With
    final int b = 0;
//~^ J33060 lombok-call-super-and-with-warnings

    K(int b) {
    }
}
