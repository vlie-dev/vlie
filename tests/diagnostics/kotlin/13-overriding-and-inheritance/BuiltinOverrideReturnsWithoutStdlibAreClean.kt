//! tests: K13007 near-miss
//! tests: K13008 near-miss
//! no-stdlib-modules: client
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=0010f20589d2e082 OPT_IN_USAGE@20:36 OPT_IN_USAGE@21:37 OPT_IN_USAGE@22:38 OPT_IN_USAGE@23:35
// ===== file: Model.kt =====
// MODULE: model
class Model
// ===== file: Overrides.kt =====
// MODULE: client -> model
interface Api {
    fun enumValue(): Enum<out Enum<*>>
    fun uints(): Collection<UInt>
    fun ulongs(): Collection<ULong>
    fun ushorts(): Collection<UShort>
    val ubytes: Collection<UByte>
}
abstract class Implementation : Api {
    abstract override fun enumValue(): Enum<*>
    abstract override fun uints(): UIntArray
    abstract override fun ulongs(): ULongArray
    abstract override fun ushorts(): UShortArray
    abstract override val ubytes: UByteArray
}
