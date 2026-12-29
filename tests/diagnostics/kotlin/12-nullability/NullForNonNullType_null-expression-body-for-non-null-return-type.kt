//! verdict: kotlinc 2.4.20 reject h=1ea462b7df0ed4af NULL_FOR_NONNULL_TYPE@3:16
//! tests: K12002 null-expression-body-for-non-null-return-type
fun g(): Int = null
            // ^^^^ K12002
