//! kotlin-module-name: api
//! verdict: javac 27.0.1.1 reject h=638c3b67d76e304e compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@18:20
// ===== file: Api.kt =====
package repro

class CallbackHost
// ===== file: UnitCallback.java =====
import kotlin.Unit;
import kotlin.jvm.functions.Function2;

final class UnitCallback implements Function2<String, Boolean, Unit> {
    @Override
    public Unit invoke(String lint, Boolean corrected) {
        return Unit.INSTANCE;
    }

    Object missing() {
        return Unit.MISSING; //~ J06006
    }
}
