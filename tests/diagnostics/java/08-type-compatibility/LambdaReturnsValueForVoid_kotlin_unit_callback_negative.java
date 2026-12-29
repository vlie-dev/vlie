//! kotlin-module-name: api
//! tests: J08043 kotlin-unit-callback
//! tests: J08019 kotlin-unit-callback
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e821597c45140f3b
// ===== file: Api.kt =====
import java.util.function.Consumer

class Bundle

class Api {
    fun withProperties(configure: Bundle.() -> Unit): Api = this

    fun acceptVoid(consumer: Consumer<Bundle>): Api = this
}
// ===== file: Use.java =====
public class Use {
    public Api check(Api api) {
        api.acceptVoid(bundle -> {
            return;
        });
        api.withProperties(bundle -> kotlin.Unit.INSTANCE);
        return api.withProperties(bundle -> {
            return kotlin.Unit.INSTANCE;
        });
    }
}
