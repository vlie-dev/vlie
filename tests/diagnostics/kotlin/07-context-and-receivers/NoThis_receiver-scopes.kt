//! verdict: kotlinc 2.4.20 accept h=9a9c08ab374f6590
//! tests: K07001 extension-property-receiver
//! tests: K07001 object-receiver
//! tests: K07001 anonymous-object-receiver
//! tests: K07001 lambda-receiver
//! tests: K07001 receiver-scopes
//! expect: none
val String.self: String get() = this
object Singleton { val self = this }
val anonymous = object { val self = this }
fun lambda(): String = with("ok") { this }
