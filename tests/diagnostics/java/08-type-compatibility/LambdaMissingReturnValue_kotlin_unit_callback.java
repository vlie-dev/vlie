//! kotlin-module-name: api
//! verdict: javac 27.0.1.1 reject h=7717e6d7ea65e263 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@16:28 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@18:24
// ===== file: Api.kt =====
import java.util.function.Consumer

class Bundle

class Api {
    fun withProperties(configure: Bundle.() -> Unit): Api = this

    fun acceptVoid(consumer: Consumer<Bundle>): Api = this
}
// ===== file: Use.java =====
public class Use {
    public void check(Api api) {
        api.withProperties(bundle -> {});
//                         ^^^^^^^^^^^^ J08044 kotlin-unit-callback
        api.acceptVoid(bundle -> {
//                     ^ J08043 value-returned-to-void-target
            return kotlin.Unit.INSTANCE;
        });
    }
}
