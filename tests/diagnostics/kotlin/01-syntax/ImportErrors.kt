//! tests: K01032 code-after-the-fault
//! at: K03002@5:1 K50001@6:1 K03002@8:1
//! verdict: kotlinc 2.4.20 reject h=7643f1b3e9e9bc27 PACKAGE_CANNOT_BE_IMPORTED@5:8 SYNTAX@5:15 SYNTAX@6:34 SYNTAX@7:29 PACKAGE_CANNOT_BE_IMPORTED@8:8 SYNTAX@8:15 SYNTAX@11:25
// A malformed import ends with its line.
import kotlin. //~ K01032 name-after-dot
import kotlin.collections.List as //~ K01032 alias-name
import kotlin.collections.* as all //~ K01032 alias-of-star
import kotlin.fun //~ K01032 keyword-in-path
import kotlin.Int as Whole

fun between(): Whole = 1
import kotlin.String as Text //~ K01032 import-after-declaration
fun usesTheLateImport(): Text = "a"
