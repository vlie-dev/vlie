//! tests: J06005 lombok-field-name-constants-as-enum
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e1542e03fd306ac0
// ===== file: q/lombok.config =====
lombok.fieldNameConstants.uppercase = true
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/experimental/FieldNameConstants.java =====
package lombok.experimental;
public @interface FieldNameConstants { lombok.AccessLevel level() default lombok.AccessLevel.PUBLIC; boolean asEnum() default false; String innerTypeName() default ""; boolean onlyExplicitlyIncluded() default false; }
// ===== file: q/Q.java =====
package q;

// The configuration writes the constants' names in upper case.
@lombok.experimental.FieldNameConstants(asEnum = true)
public class Q {
    int someField;
}
// ===== file: p/Fn.java =====
package p;

import lombok.experimental.FieldNameConstants;

// asEnum = true makes Fields an enum with a constant per field, which a
// switch covers and whose valueOf and name a caller reads.
@FieldNameConstants(asEnum = true)
class Fn {
    int alpha;
    String beta;
    static int gamma;
}

class Uses {
    int pick(Fn.Fields f) {
        switch (f) {
            case alpha:
                return 1;
            case beta:
                return 2;
            default:
                return 0;
        }
    }

    String name() {
        return Fn.Fields.valueOf("alpha").name() + Fn.Fields.values().length
            + q.Q.Fields.SOME_FIELD.ordinal();
    }
}
