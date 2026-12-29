//! tests: K11003 generic-call-overloaded-bound-callable-ref
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=fd866d7bd1d4afcf
import java.lang.reflect.Type

class Adapter<T>

class Registry {
    fun <T> adapter(type: Type): Adapter<T> = Adapter()
    fun <T> adapter(rawType: Class<T>): Adapter<T> = Adapter()
    fun <T> adapter(type: Type, vararg annotations: Class<out Annotation>): Adapter<T> = Adapter()
}

object Mapper {
    fun convert(type: Type): String = type.hashCode().toString()
    fun convert(num: Int): String = num.toString()
}

fun resolveAll(subtypes: List<Type>, registry: Registry): Pair<List<Adapter<Any>>, List<String>> {
    val adapters: List<Adapter<Any>> = subtypes.map(registry::adapter)
    val names = subtypes.map(Mapper::convert)
    return adapters to names
}
