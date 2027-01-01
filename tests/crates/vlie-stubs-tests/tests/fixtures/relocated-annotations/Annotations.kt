// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Compiled with kotlinc -language-version 2.0 Annotations.kt (so annotations
// stay JVM-bytecode-only and are not embedded in `@Metadata`), then `orig/ann/`
// classes relocated by package replacement to `shaded/ann/` (rewriting bytecode
// class names, descriptors, generic signatures, and class entries in
// `@Metadata.d2` while leaving compound JVM descriptors in `@Metadata.d2`
// unrelocated); `plain/ann/` stays unrelocated.
package orig.ann

@Target(
    AnnotationTarget.FUNCTION,
    AnnotationTarget.CONSTRUCTOR,
    AnnotationTarget.PROPERTY,
    AnnotationTarget.PROPERTY_GETTER,
    AnnotationTarget.FIELD,
)
@Retention(AnnotationRetention.BINARY)
annotation class Tag(val id: String)

@Target(AnnotationTarget.FIELD)
@Retention(AnnotationRetention.BINARY)
annotation class FieldTag(val id: String)

class Foo
interface Iface
open class Klass
@JvmInline value class IntVal(val raw: Int)

class AnnotatedHolder<T : Foo> @Tag("ctor") constructor(
    @field:FieldTag("field")
    @get:Tag("getter")
    var prop: Foo,
) {
    @Tag("fn")
    fun take(x: Foo): T = throw UnsupportedOperationException()

    @Tag("ext-prop")
    val Foo.ext: Foo
        get() = this

    fun <U : Int> primBound(t: U, x: Foo) {}
    fun <U> multiBound(t: U, x: Foo) where U : Iface, U : Klass {}
    fun contraArray(xs: Array<in Foo>, y: Foo) {}
    fun valueParam(v: IntVal, x: Foo) {}

    inner class Inner(x: Foo) {
        fun outerBound(): T = throw UnsupportedOperationException()
    }
}
