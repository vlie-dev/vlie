//! kotlin-module-name: repro
//! verdict: javac 27.0.1.1 reject h=b0f986597e5fc408 compiler.err.not.def.public.cant.access@12:13 compiler.err.not.def.public.cant.access@13:13 compiler.err.not.def.public.cant.access@17:16 compiler.err.not.def.public.cant.access@21:16
// ===== file: repro/PrivateTypes.kt =====
package repro

private enum class V2 { A }

private object Helper
// ===== file: other/UseCrossPackage.java =====
package other;

import repro.Helper; //~ J04006
import repro.V2; //~ J04006

public class UseCrossPackage {
    Object fromOtherPackage() {
        return V2.A; //~ J04006
    }

    Object helperFromOtherPackage() {
        return Helper.INSTANCE; //~ J04006
    }
}
