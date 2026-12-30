//! release: 8
//! compilation: J33005 J33006 J33007
//! tests: J06005 signature-polymorphic-call-through-foreign-stub-name
//! tests: J08001 platform-class-over-foreign-stub
//! tests: J11002 platform-class-over-foreign-stub
//! from: netty/common/src/main/java/io/netty/util/internal/CleanerJava6.java
//! verdict: javac 27.0.1.1 accept h=4adefeef8d850d22 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.warn.option.obsolete.target@0:0
// ===== file: stub/java/lang/invoke/MethodHandle.java =====
// MODULE: :stub ->
package java.lang.invoke;

public class MethodHandle {
    @java.lang.annotation.Target({java.lang.annotation.ElementType.METHOD})
    @java.lang.annotation.Retention(java.lang.annotation.RetentionPolicy.RUNTIME)
    @interface PolymorphicSignature {
    }
}
// ===== file: app/Cleaner.java =====
// MODULE: :app -> :stub
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.nio.ByteBuffer;

class Cleaner {
    static boolean clean(ByteBuffer buffer) throws Throwable {
        MethodHandles.Lookup lookup = MethodHandles.lookup();
        MethodHandle run = lookup.findVirtual(Cleaner.class, "run", MethodType.methodType(void.class));
        MethodHandle skip = MethodHandles.dropArguments(run, 1, ByteBuffer.class);
        skip.invokeExact(new Cleaner(), buffer);
        MethodHandle isNull =
                lookup.findStatic(Cleaner.class, "isNull", MethodType.methodType(boolean.class, Object.class));
        return (boolean) isNull.invokeExact((Object) buffer);
    }

    void run() {}

    static boolean isNull(Object o) {
        return o == null;
    }
}
