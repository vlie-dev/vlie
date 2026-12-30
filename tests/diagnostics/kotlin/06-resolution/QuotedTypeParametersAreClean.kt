//! expect: none
class QuotedType<`Value Type`>(val item: `Value Type`)

fun <`Item`> identity(value: `Item`): `Item` = value

fun <`T`> copy(value: T): T = value
