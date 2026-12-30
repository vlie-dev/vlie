//! tests: J23001 lombok-sneaky-throws-exempts-the-body
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=233026d6841b641c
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
    @SneakyThrows
    void run() {
        throw new IOException();
    }

    @SneakyThrows(IOException.class)
    Sneaky() {
        throw new IOException();
    }

    void caller() {
        run();
    }
}
