//! verdict: kotlinc 2.4.20 accept h=95b4ccde4c2db791
//! expect: none
// `KType.classifier` belongs to another module, so the `is` branch can't
// smart-cast it. The index needs no smart cast: `Map<out K, V>.get(key: K)`
// takes the declared `KClassifier?`.
import java.lang.reflect.Type
import kotlin.reflect.KClass
import kotlin.reflect.KClassifier
import kotlin.reflect.KParameter
import kotlin.reflect.KTypeParameter

fun typeOf(parameter: KParameter, typeMap: Map<KClassifier, Type>, fallback: Type): Type? =
    when (parameter.type.classifier) {
        is KClass<*> -> null
        is KTypeParameter -> typeMap[parameter.type.classifier] ?: fallback
        else -> null
    }
