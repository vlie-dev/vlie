//! release: 11
//! kotlin-module-name: suspendresults
//! tests: J11003 kotlin-suspend-result-bound
//! verdict: javac 27.0.1.1 reject h=c38e0c12feb460e6 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@22:24 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@24:27
// ===== file: Service.kt =====
class Service {
    suspend fun abort(): kotlin.Nothing = error("abort")
    suspend fun absent(): Nothing? = null
    suspend fun number(): Int = 1
    suspend fun boxedVoid(): java.lang.Void? = null
}
// ===== file: Use.java =====
import kotlin.coroutines.Continuation;

class Use {
    void call(Service service, Continuation<String> strings,
              Continuation<Number> numbers, Continuation<Object> objects) {
        service.abort(strings);
        service.absent(strings);
        service.number(numbers);
        service.boxedVoid(objects);
        service.number(strings); // guaranteed incompatible result bound
//                     ^ J11003 kotlin-suspend-result-bound
        service.boxedVoid(strings);
//                        ^ J11003 kotlin-suspend-result-bound
    }
}
