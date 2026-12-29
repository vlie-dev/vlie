//! tests: J06005 lombok-config-changes-names
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=93228462156eff41
// ===== file: lombok.config =====
lombok.accessors.chain = true
lombok.getter.noIsPrefix = true
lombok.log.fieldName = LOGGER
lombok.builder.className = Make*
// ===== file: p/inner/lombok.config =====
config.stopBubbling = true
lombok.accessors.fluent = true
lombok.log.fieldIsStatic = false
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
// ===== file: lombok/Builder.java =====
package lombok;
public @interface Builder {}
// ===== file: lombok/extern/java/Log.java =====
package lombok.extern.java;
public @interface Log { String topic() default ""; }
// ===== file: p/A.java =====
package p;

import lombok.Builder;
import lombok.Getter;
import lombok.Setter;
import lombok.extern.java.Log;

@Getter
@Setter
@Builder
@Log
class A {
    boolean ok;
    int n;

    static void run() {
        LOGGER.info("a");
    }
}
// ===== file: p/inner/B.java =====
package p.inner;

import lombok.Getter;
import lombok.Setter;
import lombok.extern.java.Log;

@Getter
@Setter
@Log
public class B {
    boolean ok;
    int n;

    void run() {
        log.info("b");
    }
}
// ===== file: p/Use.java =====
package p;

import p.inner.B;

class Use {
    static Object run(A a, B b) {
        A chained = a.setOk(true).setN(1);
        A.MakeA builder = A.builder().ok(true).n(2);
        boolean ok = chained.getOk() && b.ok(false).n(3).ok();
        return builder.build().getN() + b.n() + (ok ? "y" : "n");
    }
}
