//! tests: K27017 feature-enabled
//! language-version: 2.5
//! options: -XXLanguage:+ContractSyntaxV2
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=f71ef9d5bd0bffb2
import kotlin.contracts.*

fun isPresent(value: Any?): Boolean contract [returns(true) implies (value != null)] {
    return value != null
}
