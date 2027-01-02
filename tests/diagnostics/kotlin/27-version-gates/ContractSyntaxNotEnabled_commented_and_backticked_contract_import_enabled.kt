//! tests: K27017 commented-and-backticked-contract-import-enabled
//! language-version: 2.5
//! options: -XXLanguage:+ContractSyntaxV2
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=50a42a0ccb7be766
import /* c */ `kotlin`./* c */`contracts`.*

fun isPresent(value: Any?): Boolean contract [returns(true) implies (value != null)] {
    return value != null
}
