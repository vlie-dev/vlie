//! processors: lombok
//! verdict: javac 27.0.1.1 accept h=09e5e2d80fc7cd9b compiler.warn.proc.messager@72:1 compiler.warn.proc.messager@74:1 compiler.warn.proc.messager@77:5 compiler.warn.proc.messager@77:5 compiler.warn.proc.messager@82:5 compiler.warn.proc.messager@82:5 compiler.warn.proc.messager@87:5 compiler.warn.proc.messager@91:5 compiler.warn.proc.messager@93:12 compiler.warn.proc.messager@95:13 compiler.warn.proc.messager@97:9 compiler.warn.proc.messager@99:9
// ===== file: lombok.config =====
lombok.val.flagUsage = WARNING
lombok.cleanup.flagUsage = WARNING
lombok.nonNull.flagUsage = WARNING
lombok.sneakyThrows.flagUsage = WARNING
lombok.getter.flagUsage = WARNING
lombok.getter.lazy.flagUsage = WARNING
lombok.helper.flagUsage = WARNING
lombok.log.flagUsage = WARNING
lombok.anyConstructor.flagUsage = WARNING
lombok.requiredArgsConstructor.flagUsage = WARNING
lombok.experimental.flagUsage = WARNING
lombok.onX.flagUsage = WARNING
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/Lombok.java =====
package lombok;
public class Lombok { public static RuntimeException sneakyThrow(Throwable t) { return null; } }
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/val.java =====
package lombok;
public @interface val {}
// ===== file: lombok/Cleanup.java =====
package lombok;
public @interface Cleanup { String value() default "close"; }
// ===== file: lombok/NonNull.java =====
package lombok;
public @interface NonNull {}
// ===== file: lombok/SneakyThrows.java =====
package lombok;
public @interface SneakyThrows { Class<? extends Throwable>[] value() default java.lang.Throwable.class; }
// ===== file: lombok/RequiredArgsConstructor.java =====
package lombok;
public @interface RequiredArgsConstructor { String staticName() default ""; AccessLevel access() default AccessLevel.PUBLIC; }
// ===== file: lombok/Getter.java =====
package lombok;
public @interface Getter {
    AccessLevel value() default AccessLevel.PUBLIC;
    AnyAnnotation[] onMethod() default {};
    boolean lazy() default false;
    @interface AnyAnnotation {}
}
// ===== file: lombok/extern/java/Log.java =====
package lombok.extern.java;
public @interface Log { String topic() default ""; }
// ===== file: lombok/experimental/Helper.java =====
package lombok.experimental;
public @interface Helper {}
// ===== file: lombok/experimental/Delegate.java =====
package lombok.experimental;
public @interface Delegate { Class<?>[] types() default {}; Class<?>[] excludes() default {}; }
// ===== file: p/F.java =====
package p;

import java.io.InputStream;
import lombok.Cleanup;
import lombok.Getter;
import lombok.NonNull;
import lombok.RequiredArgsConstructor;
import lombok.SneakyThrows;
import lombok.experimental.Delegate;
import lombok.experimental.Helper;
import lombok.extern.java.Log;
import lombok.val;

// Each feature lombok.config flags is reported where it is used.
@Log
//~^ J33060 lombok-flag-usage-at-each-use
@RequiredArgsConstructor
//~^ J33060 lombok-flag-usage-at-each-use
class F {
    @Getter(lazy = true)
//~^ J33060 lombok-flag-usage-at-each-use
//~^^ J33060 lombok-flag-usage-at-each-use
    private final int lz = 1;

    @Getter(onMethod_ = @Deprecated)
//~^ J33060 lombok-flag-usage-at-each-use
//~^^ J33060 lombok-flag-usage-at-each-use
    int g;

    @Delegate
//~^ J33060 lombok-flag-usage-at-each-use
    private final Runnable r = null;

    @SneakyThrows
//~^ J33060 lombok-flag-usage-at-each-use
    void s(@NonNull String x, InputStream source) {
//~^ J33060 lombok-flag-usage-at-each-use
        val v = 1;
//~^ J33060 lombok-flag-usage-at-each-use
        @Cleanup InputStream in = source;
//~^ J33060 lombok-flag-usage-at-each-use
        @Helper
//~^ J33060 lombok-flag-usage-at-each-use
        class H {
            void hh() {}
        }
        hh();
    }
}
