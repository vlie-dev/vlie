//! tests: K27017 commented-and-backticked-contract-import
//! tests: K27017 report-once
//! language-version: 2.5
//! verdict: kotlinc 2.5.0 reject h=f10362410cc8237f UNSUPPORTED_FEATURE@7:46 INITIALIZER_TYPE_MISMATCH@11:14
import /* c */ `kotlin`./* c */`contracts`.*

fun isPresent(value: Any?): Boolean contract [returns(true) implies (value != null)] { //~ K27017 commented-and-backticked-contract-import
    return value != null
}

val bad: Int = "text" //~ K08001
