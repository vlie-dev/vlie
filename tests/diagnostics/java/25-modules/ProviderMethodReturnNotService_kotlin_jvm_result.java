//! tests: J25039 kotlin-provider-jvm-return
//! kotlin-module-name: m
//! options: --add-reads m=ALL-UNNAMED
//! verdict: javac 27.0.1.1 reject h=165fd0b74c5c2f37 compiler.err.service.implementation.provider.return.must.be.subtype.of.service.interface@36:10 compiler.err.service.implementation.provider.return.must.be.subtype.of.service.interface@38:10
// ===== file: modulepath/kotlin.stdlib/module-info.java =====
// Kotlin uses the compiler's standard library, supplied on the class path.
module kotlin.stdlib {}
// ===== file: q/Providers.kt =====
// MODULE: :main ->
package q

object Primitive {
    @JvmStatic fun provider(): Int = 0
}

object Void {
    @JvmStatic fun provider(): Unit {}
}

object Boxed {
    @JvmStatic fun provider(): Int? = null
}

object BoxedUnit {
    @JvmStatic fun provider(): Unit? = null
}

object Text {
    @JvmStatic fun provider(): String = ""
}
// ===== file: module-info.java =====
// MODULE: :main ->
module m {
    requires kotlin.stdlib;
    provides java.lang.Object with
        q.Primitive,
        //~^ J25039 kotlin-primitive-return
        q.Void,
        //~^ J25039 kotlin-void-return
        q.Boxed, q.BoxedUnit;
    provides java.lang.String with q.Text;
}
