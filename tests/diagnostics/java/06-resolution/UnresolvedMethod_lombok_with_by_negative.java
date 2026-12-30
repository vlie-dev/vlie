//! tests: J06005 lombok-with-by-resolves
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8b5a022c75d641d3
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/AllArgsConstructor.java =====
package lombok;
public @interface AllArgsConstructor { String staticName() default ""; AccessLevel access() default AccessLevel.PUBLIC; }
// ===== file: lombok/experimental/WithBy.java =====
package lombok.experimental;
public @interface WithBy { lombok.AccessLevel value() default lombok.AccessLevel.PUBLIC; }
// ===== file: p/W.java =====
package p;

import java.util.List;
import lombok.AllArgsConstructor;
import lombok.experimental.WithBy;

// @WithBy gives each field a withXBy taking the operator its type asks for.
@WithBy
@AllArgsConstructor
class W<T> {
    final boolean a;
    final long b;
    final double c;
    final String d;
    final char e;
    final List<T> f;
    final float g;
}

class Uses {
    W<String> change(W<String> w) {
        return w.withABy(x -> !x)
            .withBBy(x -> x + 1)
            .withCBy(x -> x * 2)
            .withDBy(String::trim)
            .withEBy(x -> x + 1)
            .withFBy(l -> l.subList(0, 1))
            .withGBy(x -> x / 2);
    }
}
