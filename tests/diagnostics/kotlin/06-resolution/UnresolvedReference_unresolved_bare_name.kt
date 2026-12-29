//! verdict: kotlinc 2.4.20 reject h=77df551c721bc5ea UNRESOLVED_REFERENCE@4:16
//! tests: K06009 unknown-name
//! tests: K06004 unresolved-bare-name
fun f(): Int = missingValue
            // ^^^^^^^^^^^^ K06004
