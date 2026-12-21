//! tests: J13011 lombok-value-makes-the-class-final
//! processors: lombok
//! verdict: javac 25.0.5 reject h=d2e0091f62ef44a1 compiler.err.cant.inherit.from.final@22:19
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/Value.java =====
package lombok;
public @interface Value { String staticConstructor() default ""; }
// ===== file: p/Val.java =====
package p;

import lombok.Value;

@Value
class Val {
    int a;
}
// ===== file: p/Sub.java =====
package p;

class Sub extends Val {
//~^ J13011 lombok-value-makes-the-class-final
    Sub() {
        super(1);
    }
}
