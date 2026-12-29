//! verdict: kotlinc 2.4.20 reject h=6e70a44ffdd06905 INAPPLICABLE_CANDIDATE@42:46
//! tests: K11003 callable-ref-of-class-name
// The name of an `object` before `::` is its instance, so the reference is
// bound; the name of a class leaves the receiver as the first parameter.
object Codec {
    val limit: Int = 8

    fun decode(source: String): Int = source.length

    fun decodeFrom(source: String, start: Int = 0): Int = source.length + start
}

class Parser {
    fun parse(source: String): Int = source.length

    companion object {
        fun decode(source: String): Int = source.length
    }
}

fun Codec.extended(source: String): Int = source.length

fun convert(transform: (String) -> Int): Int = transform("")

fun supply(value: () -> Int): Int = value()

fun member(): Int = convert(Codec::decode) + convert(Codec::decodeFrom)

fun companion(): Int = convert(Parser.Companion::decode)

fun extension(): Int = convert(Codec::extended)

fun property(): Int = supply(Codec::limit)

fun mapped(values: List<String>): List<Int> = values.map(Codec::decodeFrom)

fun unbound(parser: Parser, use: (Parser, String) -> Int): Int {
    val parse: (Parser, String) -> Int = Parser::parse
    return parse(parser, "") + convert(parser::parse) + use(parser, "")
}

fun unboundForBound(): Int = convert(Parser::parse)
 //                          ^^^^^^^^^^^^^^^^^^^^^^ K11003
