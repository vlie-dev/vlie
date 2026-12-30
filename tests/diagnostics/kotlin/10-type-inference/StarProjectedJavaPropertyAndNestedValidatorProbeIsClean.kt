//! verdict: kotlinc 2.4.20 accept h=a55f5be6c0ce060b
// ===== file: JavaStarProps.java =====
import java.util.function.Consumer;

public class JavaStarProps {
    // #2384 (kt79777)
    public interface BreakpointProperties<T> {}
    public interface Breakpoint<P extends BreakpointProperties> {}
    public interface BreakpointType<B extends Breakpoint<P>, P extends BreakpointProperties> {}
    public static class BreakpointImpl<S extends Breakpoint<P>, P extends BreakpointProperties> {
        public BreakpointType<S, P> getType() { return null; }
    }

    // #2868 (star-projected recursively bounded Java base receiver)
    public interface EndpointSpec { void advice(String s); }
    public static abstract class BaseFlow<B extends BaseFlow<B>> {
        public B filter(String name, Consumer<EndpointSpec> config) { return null; }
    }
    public static class FlowDef<B extends FlowDef<B>> extends BaseFlow<B> {}

    // #3091 (WebTestClient.ResponseSpec.expectBody)
    public interface BodySpec<B, S extends BodySpec<B, S>> {
        S isEqualTo(B expected);
    }
    public interface ResponseSpec {
        <B> BodySpec<B, ?> expectBody(Class<B> bodyType);
    }
}
// ===== file: Use.kt =====
import kotlin.reflect.KProperty1

// #2384
fun <B : JavaStarProps.Breakpoint<P>, P : JavaStarProps.BreakpointProperties<*>> consumeBreakpoint(
    breakpointType: JavaStarProps.BreakpointType<B, P>,
) {}
fun testBreakpoint(breakpoint: JavaStarProps.BreakpointImpl<*, *>) {
    consumeBreakpoint(breakpoint.type)
}

// #2868
class SpecWrapper(val spec: JavaStarProps.EndpointSpec) { fun tag() {} }
fun probeFlow(flow: JavaStarProps.FlowDef<*>, name: String, configure: SpecWrapper.() -> Unit) {
    flow.filter(name) { configure(SpecWrapper(it)) }
}

// #3091
inline fun <reified B : Any> JavaStarProps.ResponseSpec.expectBody(): JavaStarProps.BodySpec<B, *> =
    expectBody(B::class.java) //~ K46001

fun testWebClient(spec: JavaStarProps.ResponseSpec) {
    spec.expectBody<String>().isEqualTo("x")
}

// #2963
class Validator<E> {
    inner class Property<T>
    fun <T> validate(prop: KProperty1<E, T>): Property<T> = Property()
}
fun <E, T : Any> Validator<E>.Property<T?>.validate(block: Validator<T>.(T) -> Unit) {}
fun <E> Validator<E>.Property<String?>.hasSize(min: Int = 0, max: Int = 10) {}
class Company(val name: String?)
class Employee(val company: Company?)
fun validateEmployee(v: Validator<Employee>) {
    v.validate(Employee::company).validate {
        validate(Company::name).hasSize(min = 3, max = 50)
    }
}
