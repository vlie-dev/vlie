//! kotlin-module-name: repro
//! verdict: javac 25.0.5 reject h=e2a3c1a0d23732b7 compiler.err.not.def.public.cant.access@12:13 compiler.err.not.def.public.cant.access@13:13 compiler.err.not.def.public.cant.access@17:16 compiler.err.not.def.public.cant.access@21:16
// ===== file: repro/PrivateTypes.kt =====
package repro

private enum class V2 { A }

private object Helper
// ===== file: other/UseCrossPackage.java =====
package other;

import repro.Helper;
import repro.V2;

public class UseCrossPackage {
    Object fromOtherPackage() {
        return V2.A; //~ J04006
    }

    Object helperFromOtherPackage() {
        return Helper.INSTANCE; //~ J04006
    }
}
