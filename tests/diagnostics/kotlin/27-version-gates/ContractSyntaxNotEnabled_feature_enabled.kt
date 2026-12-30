//! tests: K27017 feature-enabled
//! language-version: 2.5
//! options: -XXLanguage:+ContractSyntaxV2
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=70f02ffbbc4eb136
import kotlin.contracts.*

fun isPresent(value: Any?): Boolean contract [returns(true) implies (value != null)] {
    return value != null
}
