//! options: -XXLanguage:+ContractSyntaxV2
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=c39faf9aaf10ac5e
import kotlin.contracts.*

fun isPresent(value: Any?): Boolean contract [
    returns(true) implies (value != null),
    returns(false),
] {
    return value != null
}

fun <T> isText(value: T): Boolean contract [returns(true) implies (value is String)] where T : Any {
    return value is String
}
