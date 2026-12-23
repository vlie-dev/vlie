//! verdict: kotlinc 2.4.20 reject h=529290d249f10773 UNSUPPORTED_FEATURE@4:46
import kotlin.contracts.*

fun isPresent(value: Any?): Boolean contract [returns(true) implies (value != null)] { //~ K27017 contract-clause-without-opt-in
    return value != null
}
