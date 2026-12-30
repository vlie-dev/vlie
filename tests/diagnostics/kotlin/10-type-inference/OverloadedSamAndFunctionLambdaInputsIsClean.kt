//! verdict: kotlinc 2.5.0 accept h=f0baf1ae2664f05e FINAL_UPPER_BOUND@29:26 RETURN_VALUE_NOT_USED_COERCION@36:42 RETURN_VALUE_NOT_USED_COERCION@51:67 RETURN_VALUE_NOT_USED_COERCION@53:61 RETURN_VALUE_NOT_USED_COERCION@53:84 RETURN_VALUE_NOT_USED_COERCION@56:59 RETURN_VALUE_NOT_USED_COERCION@57:47
// ===== file: JavaSamOverloads.java =====
import java.util.List;
import java.util.function.Consumer;

public class JavaSamOverloads {
    public interface Action<T> { void execute(T t); }
    public interface ThrowingConsumer<T> extends Consumer<T> {
        @Override default void accept(T t) {}
        void acceptThrows(T t) throws Throwable;
    }
    public interface Flow { void configure(String value); }

    public static class ListAssert<T> {
        public ListAssert<T> anySatisfy(Consumer<? super T> req) { return this; }
        public ListAssert<T> anySatisfy(ThrowingConsumer<? super T> req) { return this; }
        @SafeVarargs
        public final ListAssert<T> satisfiesAll(Consumer<? super T>... reqs) { return this; }
        @SafeVarargs
        public final ListAssert<T> satisfiesAll(ThrowingConsumer<? super T>... reqs) { return this; }
    }

    public static <T> ListAssert<T> assertList(List<T> list) { return new ListAssert<>(); }
}
// ===== file: Use.kt =====
class Variant(val name: String)
class Selector

interface Components<V : Variant> {
    fun onVariants(selector: Selector = Selector(), callback: (V) -> Unit)
    fun onVariants(selector: Selector = Selector(), callback: JavaSamOverloads.Action<V>)
}

class Scope {
    fun route(block: Scope.() -> Unit) {
        route { definition -> definition.length } //~ K46001
    }
    fun route(block: JavaSamOverloads.Flow) {}
}

fun interface Interceptor {
    fun intercept(chain: String): Int
}

class ClientBuilder {
    fun addInterceptor(interceptor: Interceptor): ClientBuilder = this
    inline fun addInterceptor(crossinline block: (String) -> Int): ClientBuilder = this
}

fun checkOverloads(messages: List<String>, comp: Components<Variant>) {
    JavaSamOverloads.assertList(messages).anySatisfy { msg -> msg.length } //~ K46001
    //~^ K46001
    JavaSamOverloads.assertList(messages).satisfiesAll({ it.length }, { msg -> msg.isEmpty() }) //~ K46001
    //~^ K46001
    //~^^ K46001
    comp.onVariants(Selector()) { variant -> variant.name.length }
    comp.onVariants { variant -> variant.name.length }
    ClientBuilder().addInterceptor { chain -> chain.length }
}
