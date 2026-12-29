//! verdict: kotlinc 2.4.20 accept h=28663b21c3b0ab63
//! expect: none
fun libraryIs(list: List<String>): Int {
    if (list is ArrayList) {
        list.ensureCapacity(1)
        return list.removeAt(0).length
    }
    return 0
}

fun libraryCast(list: List<String>): Int {
    list as ArrayList
    list.ensureCapacity(1)
    return list.removeAt(0).length
}

fun librarySafeCast(list: List<String>): Int {
    list as? ArrayList ?: return 0
    list.ensureCapacity(1)
    return list.removeAt(0).length
}

fun libraryWhen(list: List<String>): Int = when (list) {
    is ArrayList -> {
        list.ensureCapacity(1)
        list.removeAt(0).length
    }
    else -> 0
}

interface Source<T>
interface Derived<T> : Source<T> { fun read(): T }
typealias DerivedAlias<T> = Derived<T>
class NestedAliases {
    typealias Member<T> = Derived<T>

    fun memberCast(source: Source<String>): Int {
        source as Member
        return source.read().length
    }
}

fun sourceIs(source: Source<String>): Int {
    if (source is DerivedAlias) return source.read().length
    return 0
}

fun sourceCast(source: Source<String>): Int {
    source as DerivedAlias
    return source.read().length
}

fun sourceSafeCast(source: Source<String>): Int {
    source as? NestedAliases.Member ?: return 0
    return source.read().length
}

fun sourceWhen(source: Source<String>): Int = when (source) {
    is NestedAliases.Member -> source.read().length
    else -> 0
}
