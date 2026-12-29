//! tests: J23001 sneaky-throws-without-plugin-in-anonymous-class
//! verdict: javac 27.0.1.1 reject h=c5ae9706d1873948 compiler.err.unreported.exception.need.to.catch.or.throw@21:17
// With no plugin registering `@SneakyThrows`, the annotation exempts nothing,
// so an anonymous class's method that throws an `IOException` it doesn't
// declare is reported.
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
            @SneakyThrows
            public void run() {
                throw new IOException();
//~^ J23001 sneaky-throws-without-plugin-in-anonymous-class
            }
        };
    }
}
