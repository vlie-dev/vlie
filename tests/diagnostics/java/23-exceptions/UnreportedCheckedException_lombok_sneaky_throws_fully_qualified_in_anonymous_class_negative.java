//! tests: J23001 lombok-sneaky-throws-fully-qualified-in-anonymous-class
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f66dbb390a9bf888
// ===== file: lombok/Lombok.java =====
package lombok;
public final class Lombok { public static RuntimeException sneakyThrow(Throwable t) { return null; } }
// ===== file: lombok/SneakyThrows.java =====
package lombok;
public @interface SneakyThrows { Class<? extends Throwable>[] value() default java.lang.Throwable.class; }
// ===== file: p/Sneaky.java =====
package p;

import java.io.IOException;

class Sneaky {
    Runnable task() {
        return new Runnable() {
            @Override
            @lombok.SneakyThrows
            public void run() {
                throw new IOException();
            }
        };
    }
}
