//! verdict: kotlinc 2.4.20 reject h=976a07978e3fc1bf UNRESOLVED_REFERENCE_WRONG_RECEIVER@8:29
//! tests: K06011 wrong-receiver-extension-unrelated
class Json
class Xml

val Xml.root: Int get() = 0

fun parse(j: Json): Int = j.root
                       // ^^^^^^ K06011
