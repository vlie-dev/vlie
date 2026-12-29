//! tests: K10005 nullable-lambda-result
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=5e0f92e50af52f4a
class Column<T>

fun integer(name: String): Column<Int> = Column()

fun <T : Any> Column<T>.nullable(): Column<T?> = Column()

fun <Unwrapped : Any, Wrapped : Any> Column<Unwrapped>.transform(
    wrap: (Unwrapped) -> Wrapped,
    unwrap: (Wrapped) -> Unwrapped,
): Column<Wrapped> = Column()

@JvmName("transformNullable")
fun <Unwrapped : Any, Wrapped : Any> Column<Unwrapped?>.transform(
    wrap: (Unwrapped?) -> Wrapped?,
    unwrap: (Wrapped?) -> Unwrapped?,
): Column<Wrapped?> = Column()

val value = integer("value")
    .nullable()
    .transform(wrap = { if (it == -1) null else it }, unwrap = { it ?: -1 })
