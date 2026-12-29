//! tests: K27017 report-once
//! tests: K27017 contract-clause-without-opt-in
//! tests: K27017 feature-disabled
//! language-version: 2.5
//! verdict: kotlinc 2.4.20 reject h=421e81acef53e8cf UNSUPPORTED_FEATURE@8:46
import kotlin.contracts.*

fun isPresent(value: Any?): Boolean contract [returns(true) implies (value != null)] { //~ K27017 contract-clause-without-opt-in
    return value != null
}
