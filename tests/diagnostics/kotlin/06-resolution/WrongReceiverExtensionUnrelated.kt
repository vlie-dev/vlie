class Json
class Xml

val Xml.root: Int get() = 0

fun parse(j: Json): Int = j.root
                       // ^^^^^^ K06011
