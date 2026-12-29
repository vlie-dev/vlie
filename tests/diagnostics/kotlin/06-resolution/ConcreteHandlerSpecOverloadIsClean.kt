//! verdict: kotlinc 2.4.20 accept h=280d9d4e49d89278
//! expect: none
// ===== file: MessageHandler.java =====
public interface MessageHandler {
    void handleMessage(Object message);
}
// ===== file: MessageHandlerSpec.java =====
import java.util.function.Supplier;
public abstract class MessageHandlerSpec<S extends MessageHandlerSpec<S, H>, H extends MessageHandler> implements Supplier<H> {
    public abstract H get();
}
// ===== file: EndpointSpec.java =====
public class EndpointSpec<H extends MessageHandler> {
}
// ===== file: FlowDsl.kt =====
class FlowDsl {
    fun <H : MessageHandler> handle(
        messageHandlerSpec: MessageHandlerSpec<*, H>,
        endpointConfigurer: (EndpointSpec<H>.() -> Unit)? = null
    ): Int = 0

    fun handle(
        service: Any,
        methodName: String? = null,
        endpointConfigurer: (EndpointSpec<MessageHandler>.() -> Unit)? = null
    ): String = ""

    fun handle(
        messageHandler: MessageHandler,
        endpointConfigurer: (EndpointSpec<MessageHandler>.() -> Unit)? = null
    ): Boolean = false

    inline fun <reified P : Any> handle(
        crossinline function: (P, Map<String, Any>) -> Any?,
        noinline endpointConfigurer: (EndpointSpec<MessageHandler>.() -> Unit)? = null
    ): Double = 0.0
}
// ===== file: Use.kt =====
fun <H : MessageHandler> probeExplicit(dsl: FlowDsl, spec: MessageHandlerSpec<*, H>): Int =
    dsl.handle(spec)

fun <H : MessageHandler> probeImplicit(dsl: FlowDsl, spec: MessageHandlerSpec<*, H>): Int =
    with(dsl) {
        handle(spec)
    }
