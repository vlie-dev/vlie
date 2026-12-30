//! verdict: kotlinc 2.5.0 reject h=66f2e346f56aac52 INITIALIZER_TYPE_MISMATCH@4:27 INITIALIZER_TYPE_MISMATCH@10:23 INITIALIZER_TYPE_MISMATCH@15:23 INITIALIZER_TYPE_MISMATCH@21:31 INITIALIZER_TYPE_MISMATCH@35:29 INITIALIZER_TYPE_MISMATCH@41:29 INITIALIZER_TYPE_MISMATCH@47:25 INITIALIZER_TYPE_MISMATCH@52:25 INITIALIZER_TYPE_MISMATCH@58:33
fun libraryIs(list: List<String>) {
    if (list is ArrayList) {
        val n: Int = list.removeAt(0) //~ K08001
    }
}

fun libraryCast(list: List<String>) {
    list as ArrayList
    val n: Int = list.removeAt(0) //~ K08001
}

fun librarySafeCast(list: List<String>) {
    list as? ArrayList ?: return
    val n: Int = list.removeAt(0) //~ K08001
}

fun libraryWhen(list: List<String>) {
    when (list) {
        is ArrayList -> {
            val n: Int = list.removeAt(0) //~ K08001
        }
        else -> {}
    }
}

interface Source<T>
interface Derived<T> : Source<T> { fun read(): T }
typealias DerivedAlias<T> = Derived<T>
class NestedAliases {
    typealias Member<T> = Derived<T>

    fun memberCast(source: Source<String>) {
        source as Member
        val n: Int = source.read() //~ K08001
    }
}

fun sourceIs(source: Source<String>) {
    if (source is DerivedAlias) {
        val n: Int = source.read() //~ K08001
    }
}

fun sourceCast(source: Source<String>) {
    source as DerivedAlias
    val n: Int = source.read() //~ K08001
}

fun sourceSafeCast(source: Source<String>) {
    source as? NestedAliases.Member ?: return
    val n: Int = source.read() //~ K08001
}

fun sourceWhen(source: Source<String>) {
    when (source) {
        is NestedAliases.Member -> {
            val n: Int = source.read() //~ K08001
        }
        else -> {}
    }
}
