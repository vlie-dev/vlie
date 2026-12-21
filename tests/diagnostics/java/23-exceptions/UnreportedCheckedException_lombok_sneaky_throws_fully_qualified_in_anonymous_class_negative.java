//! tests: J23001 lombok-sneaky-throws-fully-qualified-in-anonymous-class
//! processors: lombok
//! expect: none
//! verdict: javac 25.0.5 accept h=aa82e641823dd3c5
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
