//! verdict: kotlinc 2.5.0 reject h=d517d8f829539576 DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE@20:21 DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE@21:21 DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE@26:21 DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE@27:21 DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE@57:11
import kotlin.reflect.KProperty

class FallbackProvider {
    fun provideDelegate(thisRef: Any?, prop: Any?): Any = Any()
    operator fun getValue(thisRef: Any?, prop: Any?): Int = 1
}

class UnmarkedGet {
    fun getValue(thisRef: Any?, prop: Any?): Int = 1
}

class UnmarkedSet {
    operator fun getValue(thisRef: Any?, prop: Any?): Int = 1
    fun setValue(thisRef: Any?, prop: Any?, value: Int) {}
}

fun localDelegates() {
    val ok: Int by FallbackProvider()
    val badGet: Int by UnmarkedGet() //~ K16014
    var badSet: Int by UnmarkedSet() //~ K16014
}

class MemberDelegates {
    val ok: Int by FallbackProvider()
    val badGet: Int by UnmarkedGet() //~ K16016
    var badSet: Int by UnmarkedSet() //~ K16016
}

interface DelBase {
    fun getValue(thisRef: Any?, p: KProperty<*>): Int
}

interface DelSub : DelBase {
    operator override fun getValue(thisRef: Any?, p: KProperty<*>): Int
}

fun <T> delSubAB(d: T): Int where T : DelBase, T : DelSub {
    val v by d
    return v
}

fun <T> delSubBA(d: T): Int where T : DelSub, T : DelBase {
    val v by d
    return v
}

interface DelPlain {
    fun getValue(thisRef: Any?, p: KProperty<*>): Int
}

interface DelOp {
    operator fun getValue(thisRef: Any?, p: KProperty<*>): Int
}

fun <T> delUnrelPlainFirst(d: T): Int where T : DelPlain, T : DelOp {
    val v by d //~ K16014
    return v
}

fun <T> delUnrelOpFirst(d: T): Int where T : DelOp, T : DelPlain {
    val v by d
    return v
}
