// ===== file: dep/Outer.kt =====
package dep

open class Outer<T> {
    inner class Inner<U>
}

open class Mid<X> : Outer<List<X>>()

// ===== file: decl/EnclosingArgs.kt =====
package decl

import dep.Outer
import dep.Outer as RenamedOuter
import dep.Mid

typealias Written = Outer<String>.Inner<Int>
typealias ViaRenamed = RenamedOuter<String>.Inner<Int>?
typealias ViaQualified = dep.Outer<String>.Inner<Int>
typealias GenericInner<A, B> = Outer<A>.Inner<B>
typealias AppliedGeneric = GenericInner<String, Int>
typealias ThroughSubQual = Mid<String>.Inner<Int>
typealias MalformedOuter = NoSuch<String>.Inner<Int>

class Sub : Outer<String>() {
    typealias ImplicitInherited = Inner<Int>
}

class DeepSub : Mid<String>() {
    typealias MultiLevelInherited = Inner<Int>
}
