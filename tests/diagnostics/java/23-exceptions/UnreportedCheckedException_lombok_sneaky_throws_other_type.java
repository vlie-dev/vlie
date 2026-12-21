//! tests: J23001 lombok-sneaky-throws-names-another-type
//! processors: lombok
//! verdict: javac 25.0.5 reject h=7718a3f906b63462 compiler.err.unreported.exception.need.to.catch.or.throw@22:9
// ===== file: lombok/Lombok.java =====
package lombok;
public final class Lombok { public static RuntimeException sneakyThrow(Throwable t) { return null; } }
// ===== file: lombok/SneakyThrows.java =====
package lombok;
public @interface SneakyThrows { Class<? extends Throwable>[] value() default java.lang.Throwable.class; }
// ===== file: p/Sneaky.java =====
package p;

import java.io.IOException;
import lombok.SneakyThrows;

class Sneaky {
    @SneakyThrows(InterruptedException.class)
    void run(boolean wait) {
        if (wait) {
            Thread.sleep(1);
        }
        throw new IOException();
//~^ J23001 lombok-sneaky-throws-names-another-type
    }
}
