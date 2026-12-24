//! source: 25
//! verdict: javac 25.0.5 reject h=e01a0b00492bcb13 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported.to.module.from.unnamed,-)@3:15 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported.to.module.from.unnamed,-)@5:15 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported.to.module.from.unnamed,-)@7:27 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported.to.module.from.unnamed,-)@10:5 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported.to.module.from.unnamed,-)@13:25 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported.to.module.from.unnamed,-)@17:32 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported.to.module.from.unnamed,-)@19:30 compiler.err.package.not.visible(compiler.misc.not.def.access.not.exported.to.module.from.unnamed,-)@22:25
import sun.nio.ch.DirectBuffer;
//~^ J04010 platform-package-not-exported
import sun.nio.ch.*;
//~^ J04010 platform-package-not-exported
import static jdk.internal.misc.Unsafe.*;
//~^ J04010 platform-package-not-exported

@jdk.internal.ValueBased
//~^ J04010 platform-package-not-exported
class PackageNotExportedToUnnamed_002 {
    Class<?> c = sun.nio.ch.DirectBuffer.class;
    //~^ J04010 platform-package-not-exported

    void use() {
        Object u = jdk.internal.misc.Unsafe.getUnsafe();
        //~^ J04010 platform-package-not-exported
        long n = jdk.internal.misc.Unsafe.ARRAY_INT_BASE_OFFSET;
        //~^ J04010 platform-package-not-exported
        java.util.function.Supplier<Object> fn =
            jdk.internal.misc.Unsafe::getUnsafe;
        //~^ J04010 platform-package-not-exported
    }
}
