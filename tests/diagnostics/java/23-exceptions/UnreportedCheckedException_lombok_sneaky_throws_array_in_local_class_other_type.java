//! tests: J23001 lombok-sneaky-throws-array-names-another-type
//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=c3b49f2a3a05dbfa compiler.err.unreported.exception.need.to.catch.or.throw@24:17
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
    void outer() {
        class Worker {
            @SneakyThrows({InterruptedException.class})
            void work(boolean wait) {
                if (wait) {
                    Thread.sleep(1);
                }
                throw new IOException();
//~^ J23001 lombok-sneaky-throws-array-names-another-type
            }
        }
        new Worker();
    }
}
