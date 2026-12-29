//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=8f851c7e3024e33f compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@50:16
// ===== file: lombok.config =====
lombok.noArgsConstructor.extraPrivate = true
lombok.equalsAndHashCode.callSuper = SKIP
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/Data.java =====
package lombok;
public @interface Data { String staticConstructor() default ""; }
// ===== file: lombok/Value.java =====
package lombok;
public @interface Value { String staticConstructor() default ""; }
// ===== file: p/Q.java =====
package p;

import lombok.Data;
import lombok.Value;

// lombok.noArgsConstructor.extraPrivate gives a @Data or @Value class that
// extends nothing a private no-argument constructor beside its own, which
// the class itself may call; a class that extends another gets none.
@Data
class Q {
    final int a;

    static Q empty() {
        return new Q();
    }
}

@Value
class R {
    int b;

    static R empty() {
        return new R();
    }
}

class Base {
}

@Data
class Sub extends Base {
    final int c;

    static Sub empty() {
        return new Sub();
//~^ J11001 lombok-extra-private-constructor
    }
}
