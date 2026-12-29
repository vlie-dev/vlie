//! tests: J23001 lombok-sneaky-throws-array-in-anonymous-class
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=da12ceaf4e643ff5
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
    Runnable task() {
        return new Runnable() {
            @Override
            @SneakyThrows({InterruptedException.class, IOException.class})
            public void run() {
                Thread.sleep(1);
                throw new IOException();
            }
        };
    }
}
